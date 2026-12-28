"""Interactive sign-in runs in the system browser, separate from terminal pairing."""
from dataclasses import dataclass, field
from http.cookies import SimpleCookie
from http.server import ThreadingHTTPServer
import json
import os
import re
import secrets
import threading
import time
from urllib.parse import parse_qs, urlsplit

import identity as auth
import linking
import login_view
import stoat_sync

FLOW_LOCK = threading.Lock()
FLOWS = {}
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
    link: linking.Request | None = None
    provider_email: str = ""
    resend: str = "1"


def inputs(value):
    parsed = parse_qs(value, max_num_fields=20, keep_blank_values=True)
    if any(len(values) != 1 for values in parsed.values()):
        raise auth.Denied("请求参数重复，请重新登录。")
    return {key: values[0] for key, values in parsed.items()}


def matches(expected, given):
    return bool(expected) and given.isascii() and secrets.compare_digest(expected, given)


class Login(stoat_sync.Preferences):
    @property
    def view(self):
        return login_view.View(self.headers.get("Accept-Language", ""))

    def page(self, data, sid=None, *, status=200):
        self.send_response(status)
        self.send_header("Content-Language", self.view.t("zh-CN", "en"))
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

    def manage_link(self):
        status, reply = linking.device(self.command, self.token(), self.headers.get("X-Stoat-Link", ""),
                                       self.headers.get("X-Stoat-Provider", ""))
        if reply:
            return self.respond(status, data=json.dumps(reply).encode(), mime="application/json")
        return self.respond(status)

    def do_PUT(self):
        if self.path == "/v1/links":
            return self.manage_link()
        return super().do_PUT()

    def do_DELETE(self):
        if self.path == "/v1/links":
            return self.manage_link()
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
        if self.path == "/v1/links":
            return self.manage_link()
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
            if self.command == "GET" and self.path == "/link":
                return self.begin(None)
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
                    return self.page(self.view.error("stale"), status=403)
                return self.submit(flow, path.path, body)
        except auth.Denied as exc:
            return self.page(self.view.error(str(exc)))
        except Exception:
            # Provider and mail errors can include credentials.
            return self.page(self.view.error())

    def begin(self, challenge):
        if challenge is not None and not re.fullmatch("[a-f0-9]{64}", challenge):
            raise auth.Denied("请从 Stoat 设置发起登录。")
        now = time.monotonic()
        sid = secrets.token_urlsafe()
        flow = Flow(challenge or "", now + auth.LOGIN_TTL)
        if challenge is None:
            flow.stage = "device"
        with FLOW_LOCK:
            for key in list(FLOWS):
                if FLOWS[key].expires <= now:
                    del FLOWS[key]
            if len(FLOWS) >= 512:
                return self.page(self.view.error("busy"), status=429)
            FLOWS[sid] = flow
        if flow.stage == "device":
            return self.page(self.view.link_device(flow.csrf), sid)
        enabled = {key for key in (*LABELS, "email") if auth.configured(key)}
        self.page(self.view.choose(flow.csrf, enabled), sid)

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
        if flow.link:
            if trusted and email and not email.lower().endswith("@users.noreply.github.com"):
                flow.provider_email = auth.email_key(email)
            linking.check(flow.link, subject, flow.provider_email)
            # Never accept a replacement destination, from the provider or the form.
            flow.claim = auth.Claim(flow.link.email, flow.provider, subject)
            flow.stage = "verify_address"
            return self.page(self.view.link_proof(flow.csrf, flow.provider, auth.email_hint(flow.link.email),
                                                  self.link_identity(flow)))
        flow.claim = auth.propose(flow.provider, subject, email, trusted)
        if not flow.claim:
            flow.stage = "address"
            return self.page(self.view.address(flow.csrf, flow.provider))
        if flow.claim.needs_code:
            flow.stage = "verify_address"
            # Do not disclose whether an unverified mailbox already has an account.
            return self.page(self.view.verify_address(flow.csrf, flow.provider, flow.claim.email))
        return self.confirm(flow)

    @staticmethod
    def link_identity(flow):
        if flow.provider_email:
            return auth.email_hint(flow.provider_email)
        return LABELS[flow.provider] + " · …" + flow.subject[-4:]

    def challenge(self, flow):
        if flow.link:
            linking.check(flow.link, flow.subject, flow.provider_email)
        try:
            code = auth.send_otp(flow.claim.email)
        except auth.Denied:
            if flow.stage == "otp" and flow.deadline > time.monotonic() and flow.attempts:
                return self.otp_page(flow, "limited")
            raise
        flow.code = code
        flow.attempts = 5
        flow.deadline = time.monotonic() + 300
        flow.stage = "otp"
        if flow.link:
            # A page reload must not resubmit an earlier resend button.
            flow.resend = secrets.token_urlsafe()
        return self.otp_page(flow)

    def otp_page(self, flow, status=""):
        email = auth.email_hint(flow.link.email) if flow.link else flow.claim.email
        self.page(self.view.otp(flow.csrf, email, status, flow.resend))

    def confirm(self, flow):
        flow.stage = "confirm"
        if flow.link:
            linking.check(flow.link, flow.subject, flow.provider_email)
            return self.page(self.view.link_proof(flow.csrf, flow.provider, auth.email_hint(flow.link.email),
                                                  self.link_identity(flow), confirm=True))
        self.page(self.view.confirm(flow.csrf, flow.claim.email, flow.challenge, flow.provider,
                                   linked=bool(flow.claim.linked_account), existing=flow.claim.existing))

    def submit(self, flow, path, body):
        provider = path[1:]
        if path == "/link" and flow.stage == "device":
            flow.link = linking.claim(body.get("device", ""))
            flow.provider = flow.link.provider
            flow.stage = "link_choice"
            flow.expires = min(flow.expires, flow.link.expires)
            return self.page(self.view.link_choice(flow.csrf, flow.provider, auth.email_hint(flow.link.email)))
        if flow.stage in ("choose", "link_choice") and provider in auth.PROVIDERS and auth.configured(provider):
            if flow.link:
                if provider != flow.link.provider:
                    return self.page(self.view.error("stale"), status=403)
                linking.check(flow.link)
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
                flow.stage == "otp" and matches(flow.resend, body.get("resend", "")))):
            return self.challenge(flow)
        elif path == "/verify" and flow.stage == "otp":
            if flow.deadline <= time.monotonic() or flow.attempts <= 0:
                flow.code = ""
                return self.otp_page(flow, "expired")
            flow.attempts -= 1
            if not matches(flow.code, body.get("code", "")):
                return self.otp_page(flow, "incorrect" if flow.attempts else "expired")
            flow.code = ""
            flow.verified = True
            return self.confirm(flow)
        elif path == "/approve" and flow.stage == "confirm":
            flow.stage = "done"
            if flow.link:
                if not flow.verified or not flow.subject or flow.deadline <= time.monotonic():
                    raise auth.Denied("验证码已失效，请重新登录。")
                remaining = linking.check(flow.link, flow.subject, flow.provider_email, approve=True)
                return self.page(self.view.link_success(remaining))
            auth.approve(flow.challenge, flow.claim, flow.verified)
            self.page(self.view.success(auth.GRANT_TTL))
        else:
            self.page(self.view.error("stale"), status=403)


if __name__ == "__main__":
    os.umask(0o077)
    auth.initialize()
    stoat_sync.DATABASE = auth.DB
    ThreadingHTTPServer(("127.0.0.1", 18743), Login).serve_forever()
