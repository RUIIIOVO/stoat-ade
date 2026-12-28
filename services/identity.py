"""Account store for Stoat. OAuth subjects are stable. An email match alone cannot link a provider."""
import base64
import hashlib
import hmac
import os
from pathlib import Path
import re
import secrets
import smtplib
import sqlite3
import ssl
import time

import tencent_mail
from contextlib import contextmanager
from email.message import EmailMessage
from urllib.parse import urlencode

ORIGIN = "https://api.stoatade.com"
DB = Path(os.environ.get("STATE_DIRECTORY", ".")) / "accounts.sqlite3"
MASTER = os.environ["STOAT_MASTER"].encode()
PROVIDERS = {
    "github": ("https://github.com/login/oauth/authorize", "https://github.com/login/oauth/access_token", "user:email"),
    "google": ("https://accounts.google.com/o/oauth2/v2/auth", "https://oauth2.googleapis.com/token", "openid email"),
}


class Denied(Exception):
    pass


def digest(data):
    return hashlib.sha256(data.encode()).hexdigest()


def b64(data):
    return base64.urlsafe_b64encode(data).decode().rstrip("=")


def email_key(raw):
    value = raw.strip()
    if not value.isascii() or len(value) > 254 or ".." in value:
        raise Denied("请输入有效的邮箱地址")
    local, sep, domain = value.rpartition("@")
    if (not sep or not re.fullmatch(r"[a-zA-Z0-9_+.%'-]{1,64}", local)
            or local.startswith(".") or local.endswith(".") or "." not in domain
            or any(not re.fullmatch(r"[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?", x) for x in domain.split("."))):
        raise Denied("请输入有效的邮箱地址")
    # No provider-specific alias rewriting. Keep dots and plus tags.
    return value.lower()


def initialize():
    with transaction() as db:
        db.executescript("""
            CREATE TABLE IF NOT EXISTS accounts(id TEXT PRIMARY KEY, email TEXT UNIQUE NOT NULL);
            CREATE TABLE IF NOT EXISTS identities(provider TEXT, subject TEXT, user_id TEXT NOT NULL REFERENCES accounts(id),
                PRIMARY KEY(provider,subject), UNIQUE(user_id,provider));
            CREATE TABLE IF NOT EXISTS sessions(token TEXT PRIMARY KEY, user_id TEXT NOT NULL REFERENCES accounts(id), expires INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS grants(challenge TEXT PRIMARY KEY, user_id TEXT NOT NULL REFERENCES accounts(id), expires INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS sent(email TEXT, at INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS snapshots(account TEXT PRIMARY KEY REFERENCES accounts(id), revision INTEGER NOT NULL, ciphertext BLOB NOT NULL);
        """)


@contextmanager
def transaction():
    db = sqlite3.connect(DB, timeout=4)
    db.execute("PRAGMA foreign_keys=ON")
    try:
        with db:
            db.execute("BEGIN IMMEDIATE")
            yield db
    finally:
        db.close()


def linked(db, provider, subject):
    return db.execute("SELECT id,email FROM identities JOIN accounts ON accounts.id=identities.user_id "
                      "WHERE provider=? AND subject=?", (provider, subject)).fetchone()


def needs_code(provider, subject, email, authoritative):
    with transaction() as db:
        existing = linked(db, provider, subject)
        if existing:
            return existing[1], False
        email = email_key(email)
        occupied = db.execute("SELECT 1 FROM accounts WHERE email=?", (email,)).fetchone()
        return email, bool(occupied) or not authoritative


def approve(challenge, provider, subject, email, mailbox_verified):
    now = int(time.time())
    with transaction() as db:
        existing = linked(db, provider, subject) if provider else None
        if existing:
            if existing[1] != email:
                raise Denied("身份绑定已变化，请重新登录")
            user = existing[0]
        else:
            email = email_key(email)
            current = db.execute("SELECT id FROM accounts WHERE email=?", (email,)).fetchone()
            if (current or not provider) and not mailbox_verified:
                raise Denied("请先用邮箱验证码登录，再绑定新的登录方式")
            if current:
                user = current[0]
            else:
                user = secrets.token_hex(16)
                db.execute("INSERT INTO accounts VALUES (?,?)", (user, email))
            if provider:
                try:
                    db.execute("INSERT INTO identities VALUES (?,?,?)", (provider, subject, user))
                except sqlite3.IntegrityError:
                    raise Denied("此邮箱已绑定其他第三方身份，请使用原登录方式。账号不会自动合并。") from None
        db.execute("DELETE FROM grants WHERE expires<=?", (now,))
        db.execute("DELETE FROM sessions WHERE expires<=?", (now,))
        db.execute("INSERT INTO grants VALUES (?,?,?)", (challenge, user, now + 90))
        return user


def redeem(proof):
    if not re.fullmatch(r"[A-Za-z0-9_-]{43}", proof):
        raise Denied("无效的登录请求")
    with transaction() as db:
        row = db.execute("DELETE FROM grants WHERE challenge=? AND expires>? RETURNING user_id",
                         (digest(proof), int(time.time()))).fetchone()
        if not row:
            return None
        token = secrets.token_urlsafe(32)
        db.execute("INSERT INTO sessions VALUES (?,?,?)", (digest(token), row[0], int(time.time()) + 86400))
        key = hmac.digest(MASTER, b"stoat/settings/v1/" + row[0].encode(), "sha256")
        return {"token": token, "key": b64(key)}


def identify(token, logout=False):
    with transaction() as db:
        if logout:
            db.execute("DELETE FROM sessions WHERE token=?", (digest(token),))
            return None
        row = db.execute("SELECT user_id FROM sessions WHERE token=? AND expires>?", (digest(token), int(time.time()))).fetchone()
        return row[0] if row else None


def configured(provider):
    if provider == "email":
        if os.environ.get("MAIL_PROVIDER") == "tencent":
            return tencent_mail.configured()
        return all(os.environ.get(k) for k in ("SMTP_HOST", "SMTP_FROM", "SMTP_USER", "SMTP_PASSWORD"))
    return all(os.environ.get(provider.upper() + suffix) for suffix in ("_ID", "_SECRET"))


def oauth_params(provider, verifier, state):
    return dict(client_id=os.environ[provider.upper()+"_ID"], response_type="code",
                redirect_uri=f"{ORIGIN}/oauth/{provider}/callback", scope=PROVIDERS[provider][2],
                state=state, code_challenge_method="S256", code_challenge=b64(hashlib.sha256(verifier.encode()).digest()))


def oauth_url(provider, verifier, state):
    return PROVIDERS[provider][0] + "?" + urlencode(oauth_params(provider, verifier, state))


def profile(provider, code, verifier):
    import requests
    params = oauth_params(provider, verifier, "")
    # Only server-to-server exchange. Never accept browser-supplied profile claims.
    r = requests.post(PROVIDERS[provider][1], timeout=8, allow_redirects=False,
                      headers={"Accept":"application/json"},
                      data=dict(client_id=params["client_id"],client_secret=os.environ[provider.upper()+"_SECRET"],
                                code=code, code_verifier=verifier, redirect_uri=params["redirect_uri"],
                                grant_type="authorization_code"))
    r.raise_for_status()
    token = r.json()["access_token"]

    def get(url):
        response = requests.get(url, timeout=8, allow_redirects=False,
                                headers={"Authorization":"Bearer "+token, "Accept":"application/json"})
        response.raise_for_status()
        return response.json()

    if provider == "google":
        data = get("https://openidconnect.googleapis.com/v1/userinfo")
        subject = data["sub"]
        address = data.get("email", "")
        verified = data.get("email_verified") is True and (
            address.lower().endswith("@gmail.com") or bool(data.get("hd")))
    else:
        subject = str(int(get("https://api.github.com/user")["id"]))
        rows = get("https://api.github.com/user/emails")
        address = next((x["email"] for x in rows if x["primary"] and x["verified"]), "")
        verified = bool(address) and not address.lower().endswith("@users.noreply.github.com")
    if not subject or len(subject)>255:
        raise Denied("第三方身份无效")
    return subject, address, verified


def send_otp(email):
    if not configured("email"):
        raise Denied("邮箱服务尚未启用，暂时无法验证或绑定新身份")
    now = int(time.time())
    with transaction() as db:
        address = digest(email)
        quota = min(int(os.environ.get("MAIL_LIMIT", "900")), 900)
        if (db.execute("SELECT COUNT(*) FROM sent").fetchone()[0] >= quota or
                db.execute("SELECT COUNT(*) FROM sent WHERE email=? AND at>?",(address,now-3600)).fetchone()[0] >= 5 or
                db.execute("SELECT 1 FROM sent WHERE email=? AND at>?",(address,now-60)).fetchone()):
            raise Denied("发送次数已达限制，请稍后再试")
        db.execute("INSERT INTO sent VALUES (?,?)", (address,now))
    code = f"{secrets.randbelow(1000000):06}"
    if os.environ.get("MAIL_PROVIDER") == "tencent":
        tencent_mail.deliver(email, code)
        return code
    message = EmailMessage()
    message["From"] = os.environ["SMTP_FROM"]
    message["To"] = email
    message["Subject"] = "Stoat 登录验证码"
    message.set_content(f"你的 Stoat 登录验证码是 {code}，5 分钟内有效。请勿向任何人透露。若非本人操作，请忽略。")
    with smtplib.SMTP_SSL(os.environ["SMTP_HOST"], int(os.environ.get("SMTP_PORT","465")),
                          timeout=8, context=ssl.create_default_context()) as smtp:
        smtp.login(os.environ["SMTP_USER"],os.environ["SMTP_PASSWORD"])
        smtp.send_message(message)
    return code
