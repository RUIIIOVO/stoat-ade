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
    resend: str = ""
    notice: str = ""
    # Public selector only. The independent HttpOnly cookie authenticates
    # the browser, and POSTs additionally require the CSRF token.
    selector: str = field(default_factory=lambda: secrets.token_hex(10))

    @property
    def cookie_name(self):
        return "__Host-stoat-" + self.selector

    @property
    def view_url(self):
        page = "login" if self.challenge else "link"
        return f"/{page}?view={self.selector}"

    def check(self):
        if self.expires <= time.monotonic():
            raise auth.Denied("本次登录已过期，请返回 Stoat 重新登录。")
        if self.stage == "done":
            return
        if self.link:
            linking.check(self.link, self.subject, self.provider_email)
        elif self.challenge:
            auth.check_login(self.challenge)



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

    def page(self, data, cookie=None, *, status=200):
        self.send_response(status)
        self.send_header("Content-Language", self.view.t("zh-CN", "en"))
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("Referrer-Policy", "same-origin")
        self.send_header("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'")
        if cookie:
            self.send_header("Set-Cookie", f"{cookie}; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age={auth.LOGIN_TTL}")
        self.end_headers()
        self.wfile.write(data)

    def account(self, db):
        if not stoat_sync.PREFERENCE_PATH.fullmatch(self.path):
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
        if self.path == stoat_sync.HISTORY:
            return self.manage_history(enable=False)
        if self.path != "/v1/session":
            return self.respond(404)
        # Login cancellation can never delete a live session.
        try:
            proof = self.token("Cancel")
            if proof:
                auth.cancel_login(proof)
                challenge = auth.digest(proof)
                with FLOW_LOCK:
                    for sid in [k for k, flow in FLOWS.items() if flow.challenge == challenge]:
                        del FLOWS[sid]
            else:
                ticket = self.token("Revoke")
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
        if stoat_sync.PREFERENCE_PATH.fullmatch(self.path):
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
            cookies = SimpleCookie(self.headers.get("Cookie", ""))
            now = time.monotonic()
            with FLOW_LOCK:
                for key in list(FLOWS):
                    if FLOWS[key].expires <= now:
                        del FLOWS[key]
                owned = [flow for name, cookie in cookies.items()
                         if name.startswith("__Host-stoat-")
                         and (flow := FLOWS.get(cookie.value)) and flow.cookie_name == name]

            if self.command == "GET":
                args = inputs(path.query)
                if path.path in ("/link", "/login"):
                    return self.open_page(owned, path.path, args)
                flow = next((f for f in owned if matches(f.state, args.get("state", ""))), None)
                if not flow or flow.provider not in LABELS or path.path != f"/oauth/{flow.provider}/callback":
                    return self.respond(404)
                with flow.lock:
                    flow.check()
                    return self.callback(flow, args)

            size = int(self.headers.get("Content-Length", "0"))
            if not 0 < size <= 2048:
                return self.respond(400)
            body = inputs(self.rfile.read(size).decode())
            flow = next((f for f in owned if matches(f.csrf, body.get("csrf", ""))), None)
            if not flow:
                return self.page(self.view.error("stale"), status=403)
            with flow.lock:
                flow.check()
                return self.submit(flow, path.path, body)
        except auth.Denied as exc:
            return self.page(self.view.error(str(exc)), status=403 if self.command == "POST" else 200)
        except Exception:
            # Provider and mail errors can include credentials.
            return self.page(self.view.error())

    def open_page(self, owned, route, args):
        if "view" in args:
            for flow in owned:
                if flow.view_url == self.path:
                    with flow.lock:
                        flow.check()
                        return self.render(flow)
            return self.page(self.view.error("stale"), status=403)

        challenge = ""
        if route == "/login":
            challenge = args.get("request", "")
            if not re.fullmatch("[a-f0-9]{64}", challenge):
                raise auth.Denied("请从 Stoat 设置发起登录。")
            for flow in owned:
                if flow.challenge == challenge:
                    with flow.lock:
                        flow.check()
                        return self.render(flow)
            auth.check_login(challenge)
        else:
            # /link is a static address. Resume a claimed device only in its
            # own browser. Different sessions can keep independent link tabs.
            claimed = []
            blank = None
            for flow in owned:
                if flow.challenge or flow.stage == "done":
                    continue
                with flow.lock:
                    try:
                        flow.check()
                    except auth.Denied:
                        continue
                    if flow.link:
                        claimed.append(flow)
                    else:
                        blank = flow
            if claimed and args.get("new") != "1":
                if len(claimed) > 1:
                    return self.page(self.view.link_list(
                        [(f.view_url, f.provider, auth.email_hint(f.link.email)) for f in claimed]))
                with claimed[0].lock:
                    claimed[0].check()
                    return self.render(claimed[0])
            if blank:
                with blank.lock:
                    blank.check()
                    return self.render(blank)

        sid = secrets.token_urlsafe(32)
        flow = Flow(challenge, time.monotonic() + auth.LOGIN_TTL,
                    stage="choose" if challenge else "device")
        with FLOW_LOCK:
            if challenge and any(f.challenge == challenge for f in FLOWS.values()):
                # A different browser must not claim a login already in progress.
                return self.page(self.view.error("stale"), status=403)
            if len(FLOWS) >= 512 or sum(f.stage != "done" for f in owned) >= 12:
                return self.page(self.view.error("busy"), status=429)
            FLOWS[sid] = flow
        return self.render(flow, f"{flow.cookie_name}={sid}")

    def redirect(self, flow):
        # All successful form submissions and OAuth callbacks end in a GET.
        # Refreshing the destination never repeats a code delivery or approval.
        self.send_response(303)
        self.send_header("Location", flow.view_url)
        self.send_header("Cache-Control", "no-store")
        self.send_header("Referrer-Policy", "no-referrer")
        self.send_header("Content-Length", "0")
        self.end_headers()

    def render(self, flow, cookie=None):
        view = self.view
        view.can_switch_link = flow.link is not None and flow.stage != "done"
        csrf = flow.csrf
        now = time.monotonic()
        if flow.stage == "done":
            seconds = max(1, int(flow.expires - now))
            data = view.link_success(seconds) if flow.link else view.success(seconds)
        elif flow.stage == "device":
            data = view.link_device(csrf)
        elif flow.stage in ("choose", "link_choice", "oauth"):
            if flow.link:
                data = view.link_choice(csrf, flow.provider, auth.email_hint(flow.link.email))
            else:
                methods = {key for key in (*LABELS, "email") if auth.configured(key)}
                data = view.choose(csrf, methods)
        elif flow.stage == "address":
            data = view.address(csrf, flow.provider)
        elif flow.stage == "otp":
            address = auth.email_hint(flow.link.email) if flow.link else flow.claim.email
            notice = flow.notice if flow.deadline > now and flow.attempts else "expired"
            data = view.otp(csrf, address, notice, flow.resend)
        elif flow.stage in ("verify_address", "confirm"):
            confirm = flow.stage == "confirm"
            if flow.verified and flow.deadline <= now:
                raise auth.Denied("验证码已失效，请重新登录。")
            if flow.link:
                name = (auth.email_hint(flow.provider_email) if flow.provider_email else
                        LABELS[flow.provider] + " · …" + flow.subject[-4:])
                data = view.link_proof(csrf, flow.provider, auth.email_hint(flow.link.email),
                                       name, confirm=confirm)
            elif confirm:
                data = view.confirm(csrf, flow.claim.email, flow.challenge, flow.provider,
                                    linked=bool(flow.claim.linked_account), existing=flow.claim.existing)
            else:
                data = view.verify_address(csrf, flow.provider, flow.claim.email)
        else:
            raise auth.Denied("本次登录已结束，请返回 Stoat。")
        return self.page(data, cookie)

    def callback(self, flow, args):
        if flow.stage != "oauth" or not matches(flow.state, args.get("state", "")):
            raise auth.Denied("授权已失效，请重新登录。")
        verifier, nonce = flow.verifier, flow.nonce
        flow.state = flow.verifier = flow.nonce = ""
        if args.get("error") or not args.get("code"):
            raise auth.Denied("授权未完成。请返回 Stoat 重新选择登录方式。")
        subject, email, trusted = auth.profile(flow.provider, args["code"], verifier, nonce)
        flow.check()
        flow.subject = subject
        if flow.link:
            if trusted and email and not email.lower().endswith("@users.noreply.github.com"):
                flow.provider_email = auth.email_key(email)
            linking.check(flow.link, subject, flow.provider_email)
            # Never accept a replacement destination, from the provider or the form.
            flow.claim = auth.Claim(flow.link.email, flow.provider, subject)
            flow.stage = "verify_address"
        else:
            flow.claim = auth.propose(flow.provider, subject, email, trusted)
            if not flow.claim:
                flow.stage = "address"
            elif flow.claim.needs_code:
                flow.stage = "verify_address"
            else:
                flow.stage = "confirm"
        return self.redirect(flow)

    def challenge(self, flow):
        # Consume the button even on failure. A timeout does not imply that
        # the provider failed to deliver the previous message.
        flow.resend = secrets.token_urlsafe()
        try:
            code = auth.send_otp(flow.claim.email)
        except auth.Denied:
            if flow.stage == "otp" and flow.deadline > time.monotonic() and flow.attempts:
                flow.notice = "limited"
                return self.redirect(flow)
            raise
        flow.code = code
        flow.attempts = 5
        flow.deadline = min(flow.expires, time.monotonic() + 300)
        flow.stage = "otp"
        flow.notice = ""
        return self.redirect(flow)

    def submit(self, flow, path, body):
        provider = path[1:]
        if path == "/link" and flow.stage == "device":
            flow.link = linking.claim(body.get("device", ""))
            flow.provider = flow.link.provider
            flow.stage = "link_choice"
            flow.expires = min(flow.expires, flow.link.expires)
            return self.redirect(flow)
        if (flow.stage in ("choose", "link_choice", "oauth")
                and provider in auth.PROVIDERS and auth.configured(provider)):
            if flow.link and provider != flow.link.provider:
                return self.page(self.view.error("stale"), status=403)
            flow.provider = provider
            flow.stage = "oauth"
            flow.subject = flow.provider_email = ""
            flow.verifier = secrets.token_urlsafe(48)
            flow.state = secrets.token_urlsafe()
            flow.nonce = secrets.token_urlsafe()
            self.send_response(303)
            self.send_header("Location", auth.oauth_url(provider, flow.verifier, flow.state, flow.nonce))
            self.send_header("Cache-Control", "no-store")
            self.send_header("Referrer-Policy", "no-referrer")
            self.send_header("Content-Length", "0")
            self.end_headers()
        elif path == "/email" and (flow.stage in ("choose", "address")
                                    or (flow.stage == "oauth" and not flow.link)):
            address = auth.email_key(body.get("email", ""))
            if flow.stage == "oauth":
                flow.state = flow.verifier = flow.nonce = flow.subject = flow.provider = ""
            flow.claim = auth.Claim(address, flow.provider, flow.subject)
            return self.challenge(flow)
        elif path == "/email" and (flow.stage == "verify_address" or (
                flow.stage == "otp" and matches(flow.resend, body.get("resend", "")))):
            return self.challenge(flow)
        elif path == "/verify" and flow.stage == "otp":
            if flow.deadline <= time.monotonic() or flow.attempts <= 0:
                flow.code = ""
                return self.redirect(flow)
            flow.attempts -= 1
            if not matches(flow.code, body.get("code", "")):
                flow.notice = "incorrect"
                return self.redirect(flow)
            flow.code = ""
            flow.verified = True
            flow.stage = "confirm"
            return self.redirect(flow)
        elif path == "/approve" and flow.stage == "confirm":
            if flow.verified and flow.deadline <= time.monotonic():
                raise auth.Denied("验证码已失效，请重新登录。")
            if flow.link:
                if not flow.verified or not flow.subject:
                    raise auth.Denied("验证码已失效，请重新登录。")
                remaining = linking.check(flow.link, flow.subject, flow.provider_email, approve=True)
            else:
                remaining = auth.approve(flow.challenge, flow.claim, flow.verified,
                                         remaining=flow.expires - time.monotonic())
            flow.stage = "done"
            flow.claim = None
            flow.expires = min(flow.expires, time.monotonic() + remaining)
            return self.redirect(flow)
        else:
            self.page(self.view.error("stale"), status=403)


class AccountServer(ThreadingHTTPServer):
    # The standard server calls service_actions even with no connected clients.
    # Bound each batch and never wait for another writer on the accept loop.
    next_sweep = 0

    def service_actions(self):
        now = time.monotonic()
        if now >= self.next_sweep:
            self.next_sweep = now + stoat_sync.sweep_history()


if __name__ == "__main__":
    os.umask(0o077)
    auth.initialize()
    stoat_sync.DATABASE = auth.DB
    AccountServer(("127.0.0.1", 18743), Login).serve_forever()
