"""Interactive user sign-in runs in the system browser, never in a terminal."""
import hmac
import json
import os
import re
import secrets
import sqlite3
import threading
import time
from html import escape
from http.cookies import SimpleCookie
from http.server import ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

import identity as auth
import stoat_sync

FLOW_LOCK = threading.Lock()
FLOWS = {}
PAGE = Path(__file__).with_name("login.html").read_text()


def form(flow, route, label, fields="", style=""):
    return f'''<form method="post" action="/{route}">
        <input type="hidden" name="csrf" value="{flow['csrf']}">{fields}
        <button class="{style}">{label}</button></form>'''


def inputs(value):
    return {key: values[0] for key, values in parse_qs(value, max_num_fields=20).items() if len(values)==1}


class Login(stoat_sync.Preferences):
    def page(self, title, content, sid=None):
        data = PAGE.replace("{{title}}", escape(title)).replace("{{body}}", content).encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("Referrer-Policy", "no-referrer")
        self.send_header("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'")
        if sid:
            self.send_header("Set-Cookie", f"__Host-stoat={sid}; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age=600")
        self.end_headers()
        self.wfile.write(data)

    def account(self):
        if self.path!="/v1/preferences":
            self.respond(404)
            return None
        user = auth.identify(self.token())
        if not user:
            self.respond(401)
        return user

    def token(self):
        value = self.headers.get("Authorization","")
        return value[7:] if re.fullmatch("Bearer [A-Za-z0-9_-]{43}",value) else ""

    def do_DELETE(self):
        if self.path=="/v1/session":
            auth.identify(self.token(),logout=True)
            return self.respond(204)
        return self.respond(404)

    def do_POST(self):
        if self.path=="/v1/session":
            try:
                result=auth.redeem(self.token())
            except auth.Denied:
                return self.respond(401)
            if not result:
                return self.respond(202)
            return self.respond(200,data=json.dumps(result).encode())
        if self.headers.get("Origin") != auth.ORIGIN:
            return self.respond(403)
        return self.browser()

    def do_GET(self):
        if self.path=="/v1/preferences":
            return super().do_GET()
        return self.browser()

    def browser(self):
        try:
            path=urlsplit(self.path)
            if self.command=="GET" and path.path=="/login":
                return self.begin(inputs(path.query).get("request",""))
            cookie=SimpleCookie(self.headers.get("Cookie",""))
            sid=cookie["__Host-stoat"].value if "__Host-stoat" in cookie else ""
            with FLOW_LOCK:
                flow=FLOWS.get(sid)
            if not flow or flow["expires"]<=time.time():
                raise auth.Denied("本次登录已过期，请返回 Stoat 重新登录")
            with flow["lock"]:
                if flow.get("done") or flow["expires"]<=time.time():
                    raise auth.Denied("本次登录已结束")
                if self.command=="GET":
                    if path.path!=f"/oauth/{flow.get('provider')}/callback":
                        return self.respond(404)
                    return self.callback(flow,inputs(path.query))
                size=int(self.headers.get("Content-Length","0"))
                if not 0<size<=2048:
                    return self.respond(400)
                body=inputs(self.rfile.read(size).decode())
                if not secrets.compare_digest(flow["csrf"],body.get("csrf","")):
                    return self.respond(403)
                return self.submit(flow,path.path,body)
        except auth.Denied as exc:
            return self.page("无法继续登录",f"<p>{escape(str(exc))}</p>")
        except Exception:
            # OAuth and SMTP exceptions may embed credentials. Never log them.
            return self.page("登录未完成","<p>请返回 Stoat 重试，或选择其他登录方式。</p>")

    def begin(self,challenge):
        if not re.fullmatch("[a-f0-9]{64}",challenge):
            raise auth.Denied("请从 Stoat 设置发起登录")
        now=time.time()
        sid=secrets.token_urlsafe()
        flow=dict(challenge=challenge,csrf=secrets.token_urlsafe(),expires=now+600,lock=threading.Lock(),stage="choose")
        with FLOW_LOCK:
            for key in list(FLOWS):
                if FLOWS[key]["expires"]<=now:
                    del FLOWS[key]
            if len(FLOWS)>=512:
                return self.respond(429)
            FLOWS[sid]=flow
        options=""
        for provider,label in [("google","Google"),("github","GitHub")]:
            if auth.configured(provider):
                options+=form(flow,provider,f"使用 {label} 继续")
        if auth.configured("email"):
            if options:
                options+='<div class="or">或</div>'
            options+=form(flow,"email","发送验证码",'<input type="email" name="email" placeholder="邮箱地址" aria-label="邮箱地址" autocomplete="email" required maxlength="254">',"primary")
        if not options:
            options="<p>登录服务正在配置中。你仍可免登录使用工作区和手机配对。</p>"
        self.page("登录 Stoat",'<p>同步偏好和快捷键。首次登录会创建账号。</p>'+options,sid)

    def callback(self,flow,args):
        state=flow.pop("state",None)
        if flow["stage"]!="oauth" or not state or not secrets.compare_digest(state,args.get("state","")):
            raise auth.Denied("授权已失效，请重新登录")
        provider=flow["provider"]
        subject,email,verified=auth.profile(provider,args["code"],flow.pop("verifier"))
        flow["subject"]=subject
        if not email or email.lower().endswith("@users.noreply.github.com"):
            with auth.transaction() as db:
                existing=auth.linked(db,provider,subject)
            if not existing:
                flow["stage"]="address"
                return self.page("验证联系邮箱",form(flow,"email","发送验证码",'<input type="email" name="email" placeholder="邮箱地址" required>'))
            email=existing[1]
        flow["email"],verify=auth.needs_code(provider,subject,email,verified)
        if verify:
            return self.challenge(flow)
        return self.confirm(flow)

    def challenge(self,flow):
        flow["otp"]=auth.send_otp(flow["email"])
        flow["attempts"]=5
        flow["deadline"]=time.time()+300
        flow["stage"]="otp"
        return self.otp_page(flow,"验证码在 5 分钟内有效。")

    def otp_page(self,flow,hint):
        self.page("查看邮箱",f'<p>{escape(flow["email"])}<br>{hint}</p>'+form(flow,"verify","验证邮箱",
                  '<input name="code" inputmode="numeric" pattern="[0-9]{6}" placeholder="6 位验证码" autocomplete="one-time-code" required>',"primary"))

    def confirm(self,flow):
        flow["stage"]="confirm"
        identity=flow.get("provider","")
        note=f'继续即允许通过 {escape(identity.title())} 登录该邮箱的账号。' if identity else ""
        self.page("核对登录设备",f'<p>{escape(flow["email"])}<br>{note}</p><strong>{flow["challenge"][:8].upper()}</strong>'
                  '<p>请核对 Stoat 中的 8 位字符。仅授权自己发起的请求。此操作不会授予终端权限。</p>'
                  +form(flow,"approve","一致，确认登录",style="primary"))

    def submit(self,flow,path,body):
        provider=path[1:]
        if flow["stage"]=="choose" and provider in auth.PROVIDERS and auth.configured(provider):
            flow.update(provider=provider,stage="oauth",verifier=secrets.token_urlsafe(48),state=secrets.token_urlsafe())
            self.send_response(303)
            self.send_header("Location",auth.oauth_url(provider,flow["verifier"],flow["state"]))
            self.send_header("Cache-Control","no-store")
            self.end_headers()
        elif path=="/email" and flow["stage"] in ("choose","address"):
            flow["email"]=auth.email_key(body["email"])
            return self.challenge(flow)
        elif path=="/verify" and flow["stage"]=="otp":
            if flow["deadline"]<=time.time() or flow["attempts"]<=0:
                raise auth.Denied("验证码已失效，请重新登录")
            flow["attempts"]-=1
            if not hmac.compare_digest(flow["otp"],body.get("code","")):
                return self.otp_page(flow,"验证码不正确，请重新输入。")
            flow.pop("otp")
            flow["verified"]=True
            return self.confirm(flow)
        elif path=="/approve" and flow["stage"]=="confirm":
            flow["done"]=True
            auth.approve(flow["challenge"],flow.get("provider"),flow.get("subject"),flow["email"],flow.get("verified",False))
            self.page("登录成功","<p>请返回 Stoat。你可以关闭此页面了。</p>")
        else:
            self.respond(403)


if __name__=="__main__":
    os.umask(0o077)
    auth.initialize()
    stoat_sync.DATABASE=auth.DB
    ThreadingHTTPServer(("127.0.0.1",18743),Login).serve_forever()
