"""Interactive sign-in runs in the system browser, separate from terminal pairing."""
from dataclasses import dataclass, field
from html import escape
from http.cookies import SimpleCookie
from http.server import ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import secrets
import threading
import time
from urllib.parse import parse_qs, urlsplit

import identity as auth
import stoat_sync

FLOW_LOCK = threading.Lock()
FLOWS = {}
PAGE = Path(__file__).with_name("login.html").read_text()
LABELS = {"github": "GitHub", "google": "Google"}


@dataclass(repr=False)
class Flow:
    challenge: str
    expires: float
    csrf: str = field(default_factory=secrets.token_urlsafe)
    lock: threading.Lock = field(default_factory=threading.Lock)
    stage: str = "choose"
    provider: str = ""
    subject: str = ""
    state: str = ""
    verifier: str = ""
    nonce: str = ""
    claim: auth.Claim | None = None
    code: str = ""
    attempts: int = 0
    deadline: float = 0
    verified: bool = False


def form(flow, route, label, fields="", style=""):
    return f'''<form method="post" action="/{route}">
        <input type="hidden" name="csrf" value="{flow.csrf}">{fields}
        <button class="{style}">{label}</button></form>'''


def inputs(value):
    parsed = parse_qs(value, max_num_fields=20, keep_blank_values=True)
    if any(len(values) != 1 for values in parsed.values()):
        raise auth.Denied("请求参数重复，请重新登录。")
    return {key: values[0] for key, values in parsed.items()}


def matches(expected, given):
    return bool(expected) and given.isascii() and secrets.compare_digest(expected, given)


def email_form(flow):
    return form(flow, "email", "发送验证码",
                '<input type="email" name="email" placeholder="邮箱地址" aria-label="邮箱地址" '
                'autocomplete="email" required maxlength="254">', "primary")


class Login(stoat_sync.Preferences):
    def page(self, title, content, sid=None):
        data = PAGE.replace("{{title}}", escape(title)).replace("{{body}}", content).encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("Referrer-Policy", "same-origin")
        self.send_header("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'")
        if sid:
            self.send_header("Set-Cookie", f"__Host-stoat={sid}; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age={auth.LOGIN_TTL}")
        self.end_headers()
        self.wfile.write(data)

    def account(self, db):
        if self.path != "/v1/preferences":
            self.respond(404)
            return None
        user = auth.identify(db, self.token())
        if not user:
            self.respond(401)
        return user

    def token(self, scheme="Bearer"):
        values = self.headers.get_all("Authorization", [])
        if len(values) == 1:
            prefix, _, token = values[0].partition(" ")
            if prefix == scheme and auth.TOKEN.fullmatch(token):
                return token
        return ""

    def do_DELETE(self):
        if self.path != "/v1/session":
            return self.respond(404)
        # Repeating a sign-out is safe when the first response was lost.
        ticket = self.token("Revoke")
        try:
            auth.revoke(ticket or self.token(), by_ticket=bool(ticket))
        except auth.Denied:
            return self.respond(401)
        self.respond(204)

    def do_POST(self):
        if self.path == "/v1/session":
            if not self.token():
                return self.respond(401)
            try:
                result = auth.redeem(self.token())
            except auth.Denied:
                return self.respond(410)
            if not result:
                return self.respond(202)
            return self.respond(200, data=json.dumps(result).encode(), mime="application/json")
        if self.headers.get("Origin") != auth.ORIGIN:
            return self.respond(403)
        return self.browser()

    def do_GET(self):
        if self.path == "/v1/preferences":
            return super().do_GET()
        if self.path == "/v1/session":
            result = auth.restore(self.token())
            if not result:
                return self.respond(401)
            return self.respond(200, data=json.dumps(result).encode(), mime="application/json")
        return self.browser()

    def browser(self):
        try:
            path = urlsplit(self.path)
            if self.command == "GET" and path.path == "/login":
                return self.begin(inputs(path.query).get("request", ""))
            cookie = SimpleCookie(self.headers.get("Cookie", ""))
            sid = cookie["__Host-stoat"].value if "__Host-stoat" in cookie else ""
            with FLOW_LOCK:
                flow = FLOWS.get(sid)
            if not flow or flow.expires <= time.monotonic():
                raise auth.Denied("本次登录已过期，请返回 Stoat 重新登录。")
            with flow.lock:
                if flow.stage == "done" or flow.expires <= time.monotonic():
                    raise auth.Denied("本次登录已结束，请返回 Stoat。")
                if self.command == "GET":
                    if flow.provider not in LABELS or path.path != f"/oauth/{flow.provider}/callback":
                        return self.respond(404)
                    return self.callback(flow, inputs(path.query))
                size = int(self.headers.get("Content-Length", "0"))
                if not 0 < size <= 2048:
                    return self.respond(400)
                body = inputs(self.rfile.read(size).decode())
                if not matches(flow.csrf, body.get("csrf", "")):
                    return self.respond(403)
                return self.submit(flow, path.path, body)
        except auth.Denied as exc:
            return self.page("无法继续登录", f"<p>{escape(str(exc))}</p>")
        except Exception:
            # Provider and mail errors can include credentials.
            return self.page("登录未完成", "<p>请返回 Stoat 重试，或选择其他登录方式。</p>")

    def begin(self, challenge):
        if not re.fullmatch("[a-f0-9]{64}", challenge):
            raise auth.Denied("请从 Stoat 设置发起登录。")
        now = time.monotonic()
        sid = secrets.token_urlsafe()
        flow = Flow(challenge, now + auth.LOGIN_TTL)
        with FLOW_LOCK:
            for key in list(FLOWS):
                if FLOWS[key].expires <= now:
                    del FLOWS[key]
            if len(FLOWS) >= 512:
                return self.respond(429)
            FLOWS[sid] = flow
        options = ""
        for provider in ("google", "github"):
            if auth.configured(provider):
                options += form(flow, provider, f"使用 {LABELS[provider]} 继续")
        if auth.configured("email"):
            if options:
                options += '<div class="or">或</div>'
            options += email_form(flow)
        if not options:
            options = "<p>登录服务暂不可用。你仍可免登录使用工作区和手机配对。</p>"
        self.page("登录 Stoat", "<p>首次登录会创建账号。登录后可同步偏好和快捷键。</p>" + options, sid)

    def callback(self, flow, args):
        if flow.stage != "oauth" or not matches(flow.state, args.get("state", "")):
            raise auth.Denied("授权已失效，请重新登录。")
        flow.state = ""
        if args.get("error") or not args.get("code"):
            raise auth.Denied("授权未完成。请返回 Stoat 重新选择登录方式。")
        verifier, nonce = flow.verifier, flow.nonce
        flow.verifier = flow.nonce = ""
        subject, email, trusted = auth.profile(flow.provider, args["code"], verifier, nonce)
        flow.subject = subject
        flow.claim = auth.propose(flow.provider, subject, email, trusted)
        if not flow.claim:
            flow.stage = "address"
            return self.page("验证联系邮箱",
                             "<p>登录服务未提供可用于收信的邮箱。请验证你要绑定的邮箱。</p>" + email_form(flow))
        if flow.claim.needs_code:
            flow.stage = "verify_address"
            # Do not disclose whether an unverified mailbox already has an account.
            return self.page("验证邮箱", f"<p>{escape(flow.claim.email)}<br>验证后可绑定 {LABELS[flow.provider]}。</p>"
                             + form(flow, "email", "发送验证码", style="primary"))
        return self.confirm(flow)

    def challenge(self, flow):
        try:
            code = auth.send_otp(flow.claim.email)
        except auth.Denied:
            if flow.stage == "otp" and flow.deadline > time.monotonic() and flow.attempts:
                return self.otp_page(flow, "暂时无法重发。请使用上次收到的验证码。")
            raise
        flow.code = code
        flow.attempts = 5
        flow.deadline = time.monotonic() + 300
        flow.stage = "otp"
        return self.otp_page(flow, "验证码在 5 分钟内有效。")

    def otp_page(self, flow, hint):
        self.page("查看邮箱", f'<p>{escape(flow.claim.email)}<br>{hint}</p>'
                  + form(flow, "verify", "验证邮箱",
                         '<input name="code" inputmode="numeric" pattern="[0-9]{6}" aria-label="验证码" '
                         'placeholder="6 位验证码" autocomplete="one-time-code" required>', "primary")
                  + form(flow, "email", "重新发送验证码", '<input type="hidden" name="resend" value="1">'))

    def confirm(self, flow):
        flow.stage = "confirm"
        name = LABELS.get(flow.provider)
        if flow.claim.linked_account:
            note = f"使用已绑定的 {name} 登录。"
        elif name:
            note = f"确认后，{name} 将绑定到此邮箱的 Stoat 账号，可用于后续登录。"
            if flow.claim.existing:
                note = f"确认后，{name} 将绑定到已有账号，并可读取其云端设置。"
        else:
            note = "确认后将使用此邮箱登录或注册。"
        self.page("核对登录设备", f'<p>{escape(flow.claim.email)}<br>{note}</p>'
                  f'<strong>{flow.challenge[:8].upper()}</strong>'
                  '<p>请核对 Stoat 中的 8 位字符。仅授权自己发起的请求。此操作不会授予终端权限。</p>'
                  + form(flow, "approve", "一致，确认登录", style="primary"))

    def submit(self, flow, path, body):
        provider = path[1:]
        if flow.stage == "choose" and provider in auth.PROVIDERS and auth.configured(provider):
            flow.provider = provider
            flow.stage = "oauth"
            flow.verifier = secrets.token_urlsafe(48)
            flow.state = secrets.token_urlsafe()
            flow.nonce = secrets.token_urlsafe()
            self.send_response(303)
            self.send_header("Location", auth.oauth_url(provider, flow.verifier, flow.state, flow.nonce))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
        elif path == "/email" and flow.stage in ("choose", "address"):
            address = auth.email_key(body.get("email", ""))
            flow.claim = auth.Claim(address, flow.provider, flow.subject)
            return self.challenge(flow)
        elif path == "/email" and (flow.stage == "verify_address" or (
                flow.stage == "otp" and body.get("resend") == "1")):
            return self.challenge(flow)
        elif path == "/verify" and flow.stage == "otp":
            if flow.deadline <= time.monotonic() or flow.attempts <= 0:
                flow.code = ""
                return self.otp_page(flow, "验证码已失效，请重新发送。")
            flow.attempts -= 1
            if not matches(flow.code, body.get("code", "")):
                return self.otp_page(flow, "验证码不正确，请重新输入。")
            flow.code = ""
            flow.verified = True
            return self.confirm(flow)
        elif path == "/approve" and flow.stage == "confirm":
            flow.stage = "done"
            auth.approve(flow.challenge, flow.claim, flow.verified)
            self.page("已确认登录", "<p>请在 90 秒内返回 Stoat 完成登录。</p>")
        else:
            self.respond(403)


if __name__ == "__main__":
    os.umask(0o077)
    auth.initialize()
    stoat_sync.DATABASE = auth.DB
    ThreadingHTTPServer(("127.0.0.1", 18743), Login).serve_forever()
