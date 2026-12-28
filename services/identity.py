"""Email ownership, linked OAuth subjects and device sessions for Stoat."""
import base64
from contextlib import contextmanager
from dataclasses import dataclass
from email.message import EmailMessage
from functools import partial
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
import threading
from urllib.parse import urlencode

import tencent_mail

ORIGIN = "https://api.stoatade.com"
DB = Path(os.environ.get("STATE_DIRECTORY", ".")) / "accounts.sqlite3"
MASTER = os.environ["STOAT_MASTER"].encode()
PROVIDERS = {
    "github": ("https://github.com/login/oauth/authorize", "https://github.com/login/oauth/access_token", "user:email"),
    "google": ("https://accounts.google.com/o/oauth2/v2/auth", "https://oauth2.googleapis.com/token", "openid email"),
}
LOGIN_TTL = 600
GRANT_TTL = 90
SESSION_TTL = 30 * 86400
TOKEN = re.compile(r"[A-Za-z0-9_-]{43}")


class Denied(Exception):
    """Only fixed, user-facing messages may leave the login service."""


def digest(data):
    return hashlib.sha256(data.encode()).hexdigest()


def b64(data):
    return base64.urlsafe_b64encode(data).decode().rstrip("=")


def email_key(raw):
    value = raw.strip()
    if not value.isascii() or len(value) > 254 or ".." in value:
        raise Denied("请输入有效的邮箱地址。")
    local, _, domain = value.rpartition("@")
    if (not re.fullmatch(r"[a-zA-Z0-9_+.%'-]{1,64}", local)
            or local.startswith(".") or local.endswith(".") or "." not in domain
            or any(not re.fullmatch(r"[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?", x) for x in domain.split("."))):
        raise Denied("请输入有效的邮箱地址。")
    # Keep the existing account normalization. Never fold dots or plus tags.
    return value.lower()


def email_hint(email):
    local, domain = email.split("@")
    return local[:1] + "***@" + domain


def initialize():
    # Only additive changes. Existing sessions retain their original deadline.
    with transaction() as db:
        db.executescript("""
            CREATE TABLE IF NOT EXISTS accounts(id TEXT PRIMARY KEY, email TEXT UNIQUE NOT NULL);
            CREATE TABLE IF NOT EXISTS identities(provider TEXT, subject TEXT, user_id TEXT NOT NULL REFERENCES accounts(id),
                PRIMARY KEY(provider,subject), UNIQUE(user_id,provider));
            CREATE TABLE IF NOT EXISTS sessions(token TEXT PRIMARY KEY, user_id TEXT NOT NULL REFERENCES accounts(id), expires INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS grants(challenge TEXT PRIMARY KEY, user_id TEXT NOT NULL REFERENCES accounts(id), expires INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS sent(email TEXT, at INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS snapshots(account TEXT PRIMARY KEY REFERENCES accounts(id), revision INTEGER NOT NULL, ciphertext BLOB NOT NULL);
            CREATE TABLE IF NOT EXISTS history_policy(
                account TEXT PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
                enabled INTEGER NOT NULL CHECK(enabled IN (0,1)), generation INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS preference_history(
                account TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
                revision INTEGER NOT NULL, archived_at INTEGER NOT NULL, ciphertext BLOB NOT NULL,
                PRIMARY KEY(account,revision));
            CREATE INDEX IF NOT EXISTS history_age ON preference_history(archived_at);
            CREATE TABLE IF NOT EXISTS revocations(
                ticket TEXT PRIMARY KEY, session TEXT NOT NULL UNIQUE REFERENCES sessions(token) ON DELETE CASCADE);
            CREATE TABLE IF NOT EXISTS finished_logins(challenge TEXT PRIMARY KEY, expires INTEGER NOT NULL);
            CREATE INDEX IF NOT EXISTS session_expiry ON sessions(expires);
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


@dataclass(frozen=True, repr=False)
class Claim:
    """Only the provider callback or the verified mailbox can propose a login."""
    email: str
    provider: str = ""
    subject: str = ""
    authoritative: bool = False
    linked_account: str = ""
    existing: bool = False

    @property
    def needs_code(self):
        return not self.linked_account and (self.existing or not self.authoritative)


def propose(provider, subject, address, authoritative):
    """No link or account is created until the device confirmation is accepted."""
    if provider not in PROVIDERS or not subject:
        raise Denied("请重新选择登录方式。")
    with transaction() as db:
        current = linked(db, provider, subject)
        if current:
            # Provider email changes must not move settings to another account.
            user, email = current
            return Claim(email, provider, subject, linked_account=user)
        if not address or address.lower().endswith("@users.noreply.github.com"):
            return None
        try:
            email = email_key(address)
        except Denied:
            return None
        existing = db.execute("SELECT 1 FROM accounts WHERE email=?", (email,)).fetchone()
        return Claim(email, provider, subject, authoritative, existing=bool(existing))


def _resolve(db, claim, verified):
    """Read-only validation. Run again under the final device transaction."""
    if claim.needs_code and not verified:
        raise Denied("请先完成邮箱验证。")
    if claim.provider:
        current = linked(db, claim.provider, claim.subject)
        if current:
            if current[1] != claim.email or claim.linked_account not in ("", current[0]):
                raise Denied("此登录方式已绑定其他账号。请使用原登录方式。")
            return current[0], False
        if claim.linked_account:
            raise Denied("账号的登录方式已变更，请重新登录。")

    # Check again under the same write lock as account creation. An email may
    # have been registered by a different device since the OAuth callback.
    email = email_key(claim.email)
    row = db.execute("SELECT id FROM accounts WHERE email=?", (email,)).fetchone()
    if row:
        if not verified:
            raise Denied("此邮箱已有账号。请重新登录并验证邮箱后再绑定。")
        if claim.provider and db.execute("SELECT 1 FROM identities WHERE user_id=? AND provider=?",
                                         (row[0], claim.provider)).fetchone():
            raise Denied("此账号已绑定另一身份，请使用原登录方式。两个账号不会自动合并。")
    return row[0] if row else None, bool(claim.provider)


def _user(db, claim, verified):
    user, link = _resolve(db, claim, verified)
    if not user:
        user = secrets.token_hex(16)
        db.execute("INSERT INTO accounts VALUES (?,?)", (user, email_key(claim.email)))
    if link:
        db.execute("INSERT INTO identities VALUES (?,?,?)", (claim.provider, claim.subject, user))
    return user


# Like browser flows and explicit links, pending approvals live only in this
# process. A restart cancels them. Only a replay marker persists, not the
# provider identity or address of a person who may have closed the native app.
_APPROVAL_LOCK = threading.Lock()
_APPROVALS = {}


def _clean(db, now):
    db.execute("DELETE FROM grants WHERE expires<=?", (now,))
    db.execute("DELETE FROM finished_logins WHERE expires<=?", (now,))
    for key, (_, _, expiry) in list(_APPROVALS.items()):
        if expiry <= now:
            del _APPROVALS[key]


def _closed(db, challenge, now):
    return db.execute(
        "SELECT 1 FROM finished_logins WHERE challenge=? AND expires>? "
        "UNION ALL SELECT 1 FROM grants WHERE challenge=? AND expires>?",
        (challenge, now, challenge, now)).fetchone() is not None


def check_login(challenge):
    with transaction() as db:
        if _closed(db, challenge, int(time.time())):
            raise Denied("本次登录已结束，请返回 Stoat。")


def approve(challenge, claim, mailbox_verified, *, remaining=GRANT_TTL):
    """Record permission to redeem. The browser cannot create accounts."""
    ttl = min(GRANT_TTL, int(remaining))
    if ttl < 1:
        raise Denied("本次登录已过期，请返回 Stoat 重新登录。")
    with _APPROVAL_LOCK:
        with transaction() as db:
            now = int(time.time())
            _clean(db, now)
            db.execute("DELETE FROM sessions WHERE expires<=?", (now,))
            if _closed(db, challenge, now):
                raise Denied("这次登录已经确认。请回到 Stoat，或重新发起登录。")
            _resolve(db, claim, mailbox_verified)
            db.execute("INSERT INTO finished_logins VALUES (?,?)", (challenge, now + LOGIN_TTL))
        _APPROVALS[challenge] = (claim, mailbox_verified, now + ttl)
    return ttl


def cancel_login(proof):
    """Require the original app's proof, never its public browser challenge."""
    if not TOKEN.fullmatch(proof):
        raise Denied("登录请求无效。")
    challenge = digest(proof)
    with _APPROVAL_LOCK, transaction() as db:
        now = int(time.time())
        _clean(db, now)
        _APPROVALS.pop(challenge, None)
        db.execute("DELETE FROM grants WHERE challenge=?", (challenge,))
        db.execute("INSERT OR REPLACE INTO finished_logins VALUES (?,?)", (challenge, now + LOGIN_TTL))


def _session(db, token, now):
    row = db.execute(
        "SELECT a.id,a.email,s.expires,r.ticket FROM sessions s "
        "JOIN accounts a ON a.id=s.user_id LEFT JOIN revocations r ON r.session=s.token "
        "WHERE s.token=? AND s.expires>?", (digest(token), now)
    ).fetchone()
    if not row:
        return None
    user, email, expires, ticket_hash = row
    providers = [p[0] for p in db.execute(
        "SELECT provider FROM identities WHERE user_id=? ORDER BY provider", (user,)
    )]
    key = hmac.digest(MASTER, b"stoat/settings/v1/" + user.encode(), "sha256")
    return {
        "key": b64(key),
        "ticket_hash": ticket_hash,
        "expires_in": expires - now,
        "profile": {
            "id": user, "email_hint": email_hint(email), "providers": providers,
            "email_enabled": configured("email"), "expires_at": expires,
            "linkable": [p for p in PROVIDERS if p not in providers and configured(p) and configured("email")],
        },
    }


def redeem(proof):
    if not TOKEN.fullmatch(proof):
        raise Denied("登录请求无效。")
    challenge = digest(proof)
    with _APPROVAL_LOCK, transaction() as db:
        now = int(time.time())
        approval = _APPROVALS.pop(challenge, None)
        if approval:
            claim, verified, expires = approval
            if expires <= now:
                raise Denied("此次登录已结束，请重新登录。")
            # Recheck ownership and create the account, identity and session
            # together. A conflict consumes the grant and rolls back all writes.
            user = _user(db, claim, verified)
        else:
            # An upgrade may leave a pre-existing, already-confirmed grant.
            row = db.execute("DELETE FROM grants WHERE challenge=? AND expires>? RETURNING user_id",
                             (challenge, now)).fetchone()
            if not row:
                if _closed(db, challenge, now):
                    raise Denied("此次登录已结束，请重新登录。")
                return None
            user = row[0]
        token = secrets.token_urlsafe(32)
        # An offline sign-out can keep just this separate, delete-only ticket.
        # Neither it nor its digest grants permission to fetch the session key.
        ticket = secrets.token_urlsafe(32)
        db.execute("INSERT INTO sessions VALUES (?,?,?)", (digest(token), user, now + SESSION_TTL))
        db.execute("INSERT INTO revocations VALUES (?,?)", (digest(ticket), digest(token)))
        return dict(_session(db, token, now), token=token, ticket=ticket)


def restore(token):
    if not TOKEN.fullmatch(token):
        return None
    with transaction() as db:
        return _session(db, token, int(time.time()))


def identify(db, token):
    row = db.execute("SELECT user_id FROM sessions WHERE token=? AND expires>?",
                     (digest(token), int(time.time()))).fetchone()
    return row[0] if row else None


def revoke(value, *, by_ticket=False):
    if not TOKEN.fullmatch(value):
        raise Denied("登录请求无效。")
    with transaction() as db:
        if by_ticket:
            db.execute("DELETE FROM sessions WHERE token=(SELECT session FROM revocations WHERE ticket=?)",
                       (digest(value),))
        else:
            db.execute("DELETE FROM sessions WHERE token=?", (digest(value),))


def configured(provider):
    if provider == "email":
        if os.environ.get("MAIL_PROVIDER") == "tencent":
            return tencent_mail.configured()
        return all(os.environ.get(k) for k in ("SMTP_HOST", "SMTP_FROM", "SMTP_USER", "SMTP_PASSWORD"))
    return all(os.environ.get(provider.upper() + suffix) for suffix in ("_ID", "_SECRET"))


def redirect_uri(provider):
    return f"{ORIGIN}/oauth/{provider}/callback"


def oauth_url(provider, verifier, state, nonce):
    params = dict(client_id=os.environ[provider.upper()+"_ID"], response_type="code",
                  redirect_uri=redirect_uri(provider), scope=PROVIDERS[provider][2],
                  state=state, code_challenge_method="S256", code_challenge=b64(hashlib.sha256(verifier.encode()).digest()))
    if provider == "google":
        params["nonce"] = nonce
    return PROVIDERS[provider][0] + "?" + urlencode(params)


def _google_claims(token, audience):
    from google.auth.transport.requests import Request
    from google.oauth2.id_token import verify_oauth2_token

    # Google verifies the signed ID token, issuer, audience, iat and expiration.
    # The per-request nonce binds these claims to this browser flow.
    return verify_oauth2_token(token, partial(Request(), timeout=8), audience)


def google_profile(token, nonce, audience):
    claims = _google_claims(token, audience)
    actual = claims.get("nonce")
    if (not isinstance(actual, str) or not actual.isascii() or not nonce
            or not secrets.compare_digest(actual, nonce) or claims.get("azp", audience) != audience):
        raise Denied("Google 授权与本次请求不匹配，请重新登录。")
    address = claims.get("email") or ""
    trusted = claims.get("email_verified") is True and (
        address.lower().endswith("@gmail.com") or bool(claims.get("hd")))
    return claims["sub"], address, trusted


def _github_get(path, token):
    import requests

    response = requests.get("https://api.github.com"+path, timeout=8, allow_redirects=False,
                            headers={"Authorization":"Bearer "+token, "Accept":"application/vnd.github+json"})
    if response.status_code != 200:
        raise Denied("未能读取 GitHub 身份，请重新登录。")
    return response.json()


def github_profile(token):
    user_id = _github_get("/user", token)["id"]
    if type(user_id) is not int or user_id <= 0:
        raise Denied("GitHub 身份无效。")
    subject = str(user_id)
    with transaction() as db:
        if linked(db, "github", subject):
            return subject, "", False
    # A private primary address can still be verified. Never take the first
    # secondary address, the public profile email or a noreply placeholder.
    rows = _github_get("/user/emails?per_page=100", token)
    address = next((x["email"] for x in rows if x["primary"] is True and x["verified"] is True), "")
    return subject, address, bool(address)


def profile(provider, code, verifier, nonce):
    import requests

    client_id = os.environ[provider.upper()+"_ID"]
    response = requests.post(
        PROVIDERS[provider][1], timeout=8, allow_redirects=False,
        headers={"Accept":"application/json"},
        data=dict(client_id=client_id, client_secret=os.environ[provider.upper()+"_SECRET"],
                  code=code, code_verifier=verifier, redirect_uri=redirect_uri(provider),
                  grant_type="authorization_code"))
    if response.status_code != 200:
        raise Denied("第三方授权未完成，请重新登录。")
    result = response.json()
    if provider == "google":
        identity = google_profile(result["id_token"], nonce, client_id)
    else:
        identity = github_profile(result["access_token"])
    if not isinstance(identity[0], str) or not 0 < len(identity[0]) <= 255:
        raise Denied("第三方身份无效。")
    return identity


def send_otp(email):
    if not configured("email"):
        raise Denied("邮箱服务尚未启用，暂时无法验证或绑定新身份")
    now = int(time.time())
    with transaction() as db:
        address = digest(email)
        quota = min(int(os.environ.get("MAIL_LIMIT", "900")), 900)
        # Reserve in the same write transaction as the limits. A timeout
        # does not prove that SES rejected the message. Never refund or retry.
        if (db.execute("SELECT COUNT(*) FROM sent").fetchone()[0] >= quota or
                db.execute("SELECT COUNT(*) FROM sent WHERE at>?", (now - 86400,)).fetchone()[0] >= 500 or
                db.execute("SELECT COUNT(*) FROM sent WHERE email=? AND at>?", (address, now - 3600)).fetchone()[0] >= 5 or
                db.execute("SELECT 1 FROM sent WHERE email=? AND at>?", (address, now - 60)).fetchone()):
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
