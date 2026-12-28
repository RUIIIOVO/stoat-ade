"""Exercise browser and native handoff with a disposable DB and local mail sink."""
import concurrent.futures
import http.client
from http.cookies import SimpleCookie
import json
import os
from pathlib import Path
import re
import secrets
import tempfile
import threading
import unittest
import urllib.parse
from unittest.mock import patch

os.environ["STOAT_MASTER"] = secrets.token_urlsafe(32)
import accounts


class SigninTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.db = Path(temp.name)/"db"
        self.enterContext(patch.object(accounts.auth, "DB", self.db))
        self.enterContext(patch.object(accounts.stoat_sync, "DATABASE", self.db))
        self.enterContext(patch.object(accounts.auth, "configured", return_value=True))
        self.enterContext(patch.dict(os.environ, GOOGLE_ID="google-app", GITHUB_ID="github-app"))
        self.mail = self.enterContext(patch.object(accounts.auth, "send_otp", return_value="010234"))
        self.profile = self.enterContext(patch.object(accounts.auth, "profile"))
        self.enterContext(patch.object(accounts, "FLOWS", {}))
        self.enterContext(patch.object(accounts.auth, "_APPROVALS", {}))
        self.enterContext(patch.object(accounts.linking, "PENDING", {}))
        accounts.auth.initialize()
        self.server = self.enterContext(accounts.ThreadingHTTPServer(("127.0.0.1", 0), accounts.Login))
        self.runner = threading.Thread(target=self.server.serve_forever, kwargs=dict(poll_interval=0.01), daemon=True)
        self.runner.start()
        self.addCleanup(self.runner.join)
        self.addCleanup(self.server.shutdown)
        self.cookie = {}
        self.begin()

    def request(self, method, path, body=None, headers=None):
        client = http.client.HTTPConnection(*self.server.server_address, timeout=3)
        try:
            client.request(method, path, body, headers or {})
            result = client.getresponse()
            self.headers = result.headers
            if result.getheader("Set-Cookie"):
                jar = SimpleCookie(self.cookie.get("Cookie", ""))
                jar.load(result.getheader("Set-Cookie").split(";")[0])
                self.cookie["Cookie"] = jar.output(header="", sep="; ").strip()
            page = result.read()
            if result.status == 303 and result.getheader("Location", "").startswith("/"):
                self.location = result.getheader("Location")
                return self.request("GET", self.location, headers=self.cookie)
            return result.status, page
        finally:
            client.close()

    def begin(self):
        self.proof = secrets.token_urlsafe(32)
        self.challenge = accounts.auth.digest(self.proof)
        status,page = self.request("GET", "/login?request="+self.challenge)
        self.assertEqual(status, 200)
        self.assertIn("HttpOnly; Secure; SameSite=Lax", self.headers["Set-Cookie"])
        self.assertIn("frame-ancestors 'none'", self.headers["Content-Security-Policy"])
        self.assertEqual(self.headers["Referrer-Policy"], "same-origin")
        self.csrf = re.search(rb'name="csrf" value="([^"]+)"', page)[1].decode()

    def submit(self, path, **kw):
        return self.request("POST", path, urllib.parse.urlencode({"csrf":self.csrf, **kw}),
                            dict(self.cookie,Origin=accounts.auth.ORIGIN))

    def exchange(self):
        return self.request("POST", "/v1/session", headers={"Authorization":"Bearer "+self.proof})

    def oauth(self, provider):
        self.assertEqual(self.submit("/"+provider)[0], 303)
        target = urllib.parse.urlsplit(self.headers["Location"])
        query = accounts.inputs(target.query)
        self.assertEqual(query["code_challenge_method"], "S256")
        self.assertEqual(query["redirect_uri"], f"{accounts.auth.ORIGIN}/oauth/{provider}/callback")
        self.assertNotIn("code_verifier", query)
        self.assertNotIn("client_secret", query)
        return query

    def callback(self, provider, state):
        return self.request("GET",f"/oauth/{provider}/callback?code=from-provider&state={state}",headers=self.cookie)[1]

    def finish(self):
        self.assertIn("已确认登录", self.submit("/approve")[1].decode())
        status, response = self.exchange()
        self.assertEqual(status, 200)
        self.assertEqual(self.headers["Cache-Control"],"no-store")
        self.assertEqual(self.headers["Content-Type"],"application/json")
        return json.loads(response)

    def counts(self):
        with accounts.auth.transaction() as db:
            return tuple(db.execute("SELECT COUNT(*) FROM " + name).fetchone()[0]
                         for name in ("accounts","identities","sessions"))

    def reopen(self):
        return self.request("GET", "/login?request=" + self.challenge, headers=self.cookie)[1].decode()

    def test_login_reopen_preserves_otp_and_never_sends_on_refresh(self):
        self.submit("/email", email="person@example.org")
        flow = next(iter(accounts.FLOWS.values()))
        original_deadline = (flow.expires, flow.deadline)
        self.submit("/verify", code="000000")
        self.assertIn("查看邮箱", self.reopen())
        self.assertEqual((flow.expires,flow.deadline,flow.attempts), (*original_deadline,4))
        self.assertEqual(len(accounts.FLOWS),1)
        self.assertEqual(self.submit("/email", email="person@example.org")[0],403)
        self.mail.assert_called_once()
        self.submit("/verify", code="010234")
        self.assertIn("核对登录设备", self.reopen())
        self.assertEqual(self.finish()["profile"]["email_hint"], "p***@example.org")

    def test_reopen_link_and_login_in_same_browser(self):
        owner = self.device_login()
        first_csrf = self.csrf
        self.submit("/email", email="new@example.org")
        self.mail.reset_mock()
        self.link_start(owner)
        self.submit("/email")
        self.assertIn("查看邮箱", self.request("GET","/link",headers=self.cookie)[1].decode())
        self.assertIn("new@example.org", self.reopen())
        self.mail.assert_called_once()
        self.assertIn("确认绑定", self.submit("/verify", code="010234")[1].decode())
        self.submit("/approve")
        self.assertEqual(self.device(owner, "POST")[0], 200)
        self.csrf = first_csrf
        self.submit("/verify", code="010234")
        self.assertNotEqual(self.finish()["profile"]["id"],owner["profile"]["id"])

    def test_cancel_before_approval_invalidates_browser_request(self):
        self.submit("/email", email="person@example.org")
        self.submit("/verify",code="010234")
        for _ in range(2):
            self.assertEqual(self.request("DELETE","/v1/session",
                                          headers={"Authorization":"Cancel "+self.proof})[0],204)
        self.assertNotIn("已确认登录",self.submit("/approve")[1].decode())
        self.assertEqual(self.exchange()[0],410)
        self.assertEqual(self.counts(),(0,0,0))

    def test_no_account_or_binding_until_device_exchange_and_cancellation(self):
        self.profile.return_value = ("google-id","owner@gmail.com",True)
        self.callback("google", self.oauth("google")["state"])
        self.assertIn("已确认登录",self.submit("/approve")[1].decode())
        self.assertEqual(self.counts(),(0,0,0))
        self.assertEqual(self.request("DELETE","/v1/session",
                                      headers={"Authorization":"Cancel "+self.proof})[0],204)
        self.assertEqual(self.exchange()[0],410)
        self.assertEqual(self.counts(),(0,0,0))

        owner = self.device_login("owner@gmail.com")
        self.begin()
        self.callback("google",self.oauth("google")["state"])
        self.submit("/email")
        self.submit("/verify",code="010234")
        self.assertIn("已确认登录",self.submit("/approve")[1].decode())
        self.assertEqual(self.counts(),(1,0,1))
        self.assertEqual(self.exchange()[0],200)
        self.assertEqual(self.counts(),(1,1,2))
        self.assertEqual(accounts.auth.restore(owner["token"])["profile"]["providers"],["google"])

    def test_multiple_logins_route_callback_by_browser_and_one_time_state(self):
        original = self.proof, self.challenge, self.csrf
        query = self.oauth("google")
        self.assertIn("使用 Google 继续",self.reopen())
        self.begin()
        second = self.proof,self.challenge,self.csrf
        other = self.oauth("google")
        self.assertNotEqual(query["state"],other["state"])
        self.profile.return_value = ("one","one@gmail.com",True)
        self.assertIn("one@gmail.com",self.callback("google",query["state"]).decode())
        self.callback("google",query["state"])
        self.profile.assert_called_once()
        self.profile.return_value = ("two","two@gmail.com",True)
        self.assertIn("two@gmail.com",self.callback("google",other["state"]).decode())
        for info,address in [(original,"o***@gmail.com"),(second,"t***@gmail.com")]:
            self.proof,self.challenge,self.csrf = info
            self.assertEqual(self.finish()["profile"]["email_hint"],address)
        self.assertEqual(self.counts(),(2,2,2))
        self.mail.assert_not_called()

    def test_redirects_contain_no_device_or_browser_credentials(self):
        page=self.submit("/email",email="example@example.com")[1]
        location=self.location
        self.assertRegex(location,r"^/login[?]view=[0-9a-f]{20}$")
        self.assertNotIn(self.csrf,location)
        self.assertEqual(self.request("GET",location)[0],403)
        self.assertEqual(self.request("GET","/login?request="+self.challenge)[0],403)
        self.assertEqual(self.request("GET",location,headers=self.cookie)[1],page)
        self.mail.assert_called_once()
        self.assertEqual(self.submit("/verify",code="010234")[0],200)
        flow=next(iter(accounts.FLOWS.values()))
        flow.deadline=0
        self.assertEqual(self.submit("/approve")[0],403)
        self.assertEqual(self.exchange()[0],202)
        self.assertEqual(self.counts(),(0,0,0))

    def test_resuming_two_bound_flows_never_changes_the_mail_recipient(self):
        owner=self.device_login("owner@example.org")
        second=self.device_login("two@example.org")
        self.link_start(owner)
        self.submit("/email")
        old_location,old_csrf=self.location,self.csrf
        self.assertEqual(self.device(second,"PUT","ABCDE-FG235")[0],201)
        page=self.request("GET","/link?new=1",headers=self.cookie)[1]
        self.csrf=re.search(rb'name="csrf" value="([^"]+)"',page)[1].decode()
        self.submit("/link",device="ABCDE-FG235")
        new_location=self.location
        menu=self.request("GET","/link",headers=self.cookie)[1].decode()
        self.assertIn(old_location,menu)
        self.assertIn(new_location,menu)
        self.assertIn("o***@example.org",self.request("GET",old_location,headers=self.cookie)[1].decode())
        self.assertIn("t***@example.org",self.request("GET",new_location,headers=self.cookie)[1].decode())
        self.mail.assert_called_once_with("owner@example.org")
        self.csrf=old_csrf
        self.submit("/verify",code="010234")
        self.submit("/approve")
        self.assertEqual(self.device(owner,"POST")[0],200)
        self.assertEqual(self.device(second,"POST","ABCDE-FG235")[0],202)

    def test_only_real_proof_can_cancel_and_cancel_prevents_further_mail(self):
        self.assertEqual(self.request("DELETE","/v1/session",
                                      headers={"Authorization":"Cancel "+self.challenge})[0],401)
        self.assertEqual(self.exchange()[0],202)
        self.assertEqual(self.request("DELETE","/v1/session",
                                      headers={"Authorization":"Cancel "+self.proof})[0],204)
        self.assertEqual(self.submit("/email",email="person@example.org")[0],403)
        self.assertNotIn("登录 Stoat", self.reopen())
        self.mail.assert_not_called()
        self.assertEqual(self.exchange()[0],410)

    def test_bilingual_login_status_and_no_third_party_page_requests(self):
        for locale, notice in (("zh-CN", "Google 登录处于测试阶段"), ("en", "Google sign-in is in testing")):
            status, page = self.request("GET", "/login?request=" + self.challenge, headers={**self.cookie, "Accept-Language":locale})
            self.assertEqual(status, 200)
            self.assertIn(notice, page.decode())
            self.assertEqual(self.headers["Content-Language"], locale)
            self.assertIn("default-src 'none'", self.headers["Content-Security-Policy"])
            self.assertNotRegex(page.decode(), r"(?i)<script|<img|https?://|<iframe")
            self.assertEqual(self.headers["Cache-Control"], "no-store")

    def test_browser_to_device(self):
        self.assertEqual(self.exchange()[0],202)
        self.assertEqual(self.submit("/email", email="person@example.org")[0],200)
        self.submit("/verify",code="000000")
        self.assertEqual(self.submit("/approve")[0],403)
        self.assertIn(self.challenge[:8].upper().encode(),self.submit("/verify",code="010234")[1])
        identity = self.finish()
        self.assertEqual(self.exchange()[0],410)
        token = identity["token"]
        auth = {"Authorization":"Bearer "+token}
        path="/v1/preferences"
        self.assertEqual(self.request("GET",path)[0],401)
        self.assertEqual(self.request("GET",path,headers=auth)[0],404)
        data=secrets.token_bytes(96)
        self.assertEqual(self.request("PUT",path,data,{**auth,"If-None-Match":"*"})[0],201)
        self.assertEqual(self.request("GET",path,headers=auth),(200,data))
        self.assertEqual(self.request("PUT",path,data,{**auth,"If-Match":'"1"'})[0],200)
        self.assertEqual(self.request("PUT",path,data,{**auth,"If-Match":'"1"'})[0],412)
        self.assertEqual(self.request("DELETE","/v1/session",headers=auth)[0],204)
        self.assertEqual(self.request("GET",path,headers=auth)[0],401)
        self.assertEqual(self.request("PUT",path,data,{**auth,"If-Match":'"2"'})[0],401)

    def test_restore_and_retry_signout_without_login_token(self):
        self.submit("/email", email="owner@example.org")
        self.submit("/verify",code="010234")
        issued = self.finish()
        path = "/v1/session"
        session = {"Authorization":"Bearer "+issued["token"]}
        status, data = self.request("GET",path,headers=session)
        self.assertEqual(status,200)
        restored = json.loads(data)
        self.assertNotIn("token",restored)
        self.assertNotIn("ticket",restored)
        self.assertNotIn(b"owner@",data)
        self.assertEqual(restored["key"],issued["key"])
        self.assertEqual(restored["profile"],issued["profile"])
        delete = {"Authorization":"Revoke "+issued["ticket"]}
        self.assertEqual(self.request("GET",path,headers=delete)[0],401)
        self.assertEqual(self.request("DELETE",path)[0],401)
        for _ in range(2):
            self.assertEqual(self.request("DELETE",path,headers=delete)[0],204)
        self.assertEqual(self.request("GET",path,headers=session)[0],401)

    def test_origin_csrf_and_attempt_limits(self):
        self.assertEqual(self.request("POST","/email","csrf="+self.csrf,self.cookie)[0],403)
        self.assertEqual(self.submit("/email",csrf="other",email="person@example.org")[0],403)
        self.mail.assert_not_called()
        self.submit("/email",email="person@example.org")
        for _ in range(5):
            self.submit("/verify",code="999999")
        self.assertNotIn(self.challenge[:8].upper().encode(),self.submit("/verify",code="010234")[1])
        self.assertEqual(self.submit("/approve")[0],403)
        self.mail.return_value = "012345"
        button = re.search(r'name="resend" value="([^"]+)"', self.reopen())[1]
        self.submit("/email",resend=button,email="changed@example.org")
        self.mail.assert_called_with("person@example.org")
        self.assertNotIn(self.challenge[:8].upper().encode(),self.submit("/verify",code="010234")[1])
        self.submit("/verify",code="012345")
        self.assertEqual(self.finish()["profile"]["email_hint"], "p***@example.org")

    def test_google_github_and_mail_share_account_after_proof(self):
        oauth = self.oauth("google")
        self.assertEqual(oauth["scope"],"openid email")
        self.assertEqual(self.request("GET","/oauth/github/callback",headers=self.cookie)[0],404)
        self.callback("google","bad-state")
        self.profile.assert_not_called()
        self.profile.return_value = ("google-id","owner@gmail.com",True)
        self.assertIn("绑定",self.callback("google",oauth["state"]).decode())
        self.callback("google",oauth["state"])
        self.profile.assert_called_once()
        _,_,verifier,nonce = self.profile.call_args.args
        self.assertEqual(nonce,oauth["nonce"])
        self.assertEqual(accounts.auth.b64(bytes.fromhex(accounts.auth.digest(verifier))),oauth["code_challenge"])
        self.mail.assert_not_called()
        first = self.finish()
        self.assertEqual(first["profile"]["providers"],["google"])

        self.begin()
        oauth = self.oauth("github")
        self.assertEqual(oauth["scope"],"user:email")
        self.profile.return_value = ("123","owner@gmail.com",True)
        self.assertIn("验证邮箱",self.callback("github",oauth["state"]).decode())
        self.assertEqual(self.submit("/approve")[0],403)
        self.mail.assert_not_called()
        self.submit("/email",email="changed@example.org")
        self.mail.assert_called_once_with("owner@gmail.com")
        self.submit("/verify",code="010234")
        second = self.finish()
        self.assertEqual(second["key"],first["key"])
        self.assertEqual(second["profile"]["providers"],["github","google"])

        self.begin()
        self.submit("/email",email="owner@gmail.com")
        self.submit("/verify",code="010234")
        last = self.finish()
        self.assertEqual(last["profile"]["id"],first["profile"]["id"])
        self.assertEqual(last["key"],first["key"])

    def test_git_hidden_address_and_google_unverified_require_otp(self):
        self.profile.return_value = ("123","",False)
        page = self.callback("github",self.oauth("github")["state"])
        self.assertIn("验证联系邮箱",page.decode())
        self.assertEqual(self.submit("/approve")[0],403)
        self.submit("/email",email="user@example.org")
        self.submit("/verify",code="010234")
        first = self.finish()

        self.begin()
        self.profile.return_value = ("new","other@example.org",False)
        self.callback("google",self.oauth("google")["state"])
        self.assertEqual(self.submit("/approve")[0],403)
        self.submit("/email")
        self.submit("/verify",code="010234")
        second = self.finish()
        self.assertNotEqual(second["profile"]["id"],first["profile"]["id"])


    def device_login(self, email="owner@example.org"):
        proof = secrets.token_urlsafe(32)
        accounts.auth.approve(accounts.auth.digest(proof), accounts.auth.Claim(email), True)
        return accounts.auth.redeem(proof)

    def device(self, issued, method, code="ABCDE-FG234", provider="github"):
        headers = {"X-Stoat-Link": accounts.auth.digest(code.replace("-", "")),
                   "X-Stoat-Provider": provider}
        if issued:
            headers["Authorization"] = "Bearer " + issued["token"]
        return self.request(method, "/v1/links", headers=headers)

    def link_page(self, code="ABCDE-FG234", locale="zh"):
        status, page = self.request("GET", "/link", headers={"Accept-Language": locale})
        self.assertEqual(status, 200)
        self.assertNotIn(b"@example.org", page)
        self.assertIn(b'action="/link"', page)
        self.assertNotIn(b"?request=", page)
        self.csrf = re.search(rb'name="csrf" value="([^"]+)"',page)[1].decode()
        return self.submit("/link",device=code)[1].decode()

    def link_start(self, owner, identity=("456", "different@example.org", True), provider="github"):
        self.assertEqual(self.device(owner,"PUT",provider=provider)[0],201)
        page = self.link_page()
        self.assertIn("o***@example.org",page)
        self.assertNotIn("owner@example.org",page)
        self.assertIn(f'action="/{provider}"',page)
        self.assertNotIn(owner["token"],page)
        self.assertNotIn(owner["key"],page)
        self.assertEqual(self.submit("/email")[0],403)
        self.assertEqual(self.submit("/"+("github" if provider=="google" else "google"))[0],403)
        self.profile.return_value = identity
        return self.callback(provider,self.oauth(provider)["state"]).decode()

    def link_verify(self):
        self.mail.assert_not_called()
        self.assertEqual(self.submit("/approve")[0],403)
        page = self.submit("/email",email="bystander@example.net")[1]
        self.mail.assert_called_once_with("owner@example.org")
        self.assertNotIn(b"owner@example.org",page)
        self.assertEqual(self.submit("/approve")[0],403)
        page = self.submit("/verify",code="010234")[1].decode()
        self.assertIn("确认绑定",page)
        self.assertNotIn("owner@example.org",page)

    def test_explicit_link_is_not_an_account_or_a_session(self):
        owner = self.device_login()
        self.assertEqual(set(owner["profile"]["linkable"]),{"google","github"})
        page = self.link_start(owner)
        self.assertIn("d***@example.org",page)
        self.assertNotIn("different@example.org",page)
        self.assertEqual(self.device(owner,"POST")[0],202)
        self.link_verify()
        self.assertEqual(self.device(owner,"POST")[0],202)
        self.assertIn("已确认绑定请求",self.submit("/approve")[1].decode())
        self.assertNotIn("已确认绑定请求",self.submit("/approve")[1].decode())
        # The browser cannot log the user in or redeem the device approval.
        self.assertEqual(self.exchange()[0],202)
        self.assertEqual(accounts.auth.restore(owner["token"])["profile"]["providers"],[])
        status, payload = self.device(owner,"POST")
        self.assertEqual(status,200)
        restored = json.loads(payload)
        self.assertNotIn("token",restored)
        self.assertNotIn("ticket",restored)
        self.assertEqual(restored["key"],owner["key"])
        self.assertEqual(restored["profile"]["id"],owner["profile"]["id"])
        self.assertEqual(restored["profile"]["expires_at"],owner["profile"]["expires_at"])
        self.assertEqual(restored["profile"]["providers"],["github"])
        self.assertEqual(restored["profile"]["linkable"],["google"])
        self.assertEqual(self.device(owner,"POST")[0],200)
        self.assertEqual(self.device(owner,"PUT","ABCDE-FG235")[0],409)
        with accounts.auth.transaction() as db:
            self.assertEqual(db.execute("SELECT email FROM accounts").fetchall(),[("owner@example.org",)])
            self.assertEqual(db.execute("SELECT count(*) FROM sessions").fetchone()[0],1)
            self.assertEqual(db.execute("SELECT count(*) FROM identities").fetchone()[0],1)
        self.begin()
        self.profile.return_value = ("456","renamed@example.com",True)
        self.callback("github", self.oauth("github")["state"])
        self.assertEqual(self.finish()["profile"]["id"], owner["profile"]["id"])

    def test_link_only_accepts_one_browser_and_same_active_session(self):
        owner = self.device_login()
        second = self.device_login()
        self.assertEqual(self.device(None,"PUT")[0],401)
        self.assertEqual(self.device({"token":owner["ticket"]},"PUT")[0],401)
        self.assertEqual(self.device(owner,"PUT",provider="email")[0],400)
        self.assertEqual(self.device(owner,"PUT")[0],201)
        self.assertEqual(self.device(owner,"PUT")[0],409)
        self.assertEqual(self.device(second,"DELETE")[0],410)
        self.assertEqual(self.device(second,"POST")[0],410)
        self.assertNotIn("o***@example.org",self.link_page("wrong"))
        self.assertIn("o***@example.org",self.link_page())
        self.assertNotIn("o***@example.org",self.link_page())
        self.assertEqual(self.device(owner,"DELETE")[0],204)
        self.assertEqual(self.device(owner,"POST")[0],410)
        self.mail.assert_not_called()

    def test_revoke_or_cancel_before_email_prevents_sending(self):
        for action in ("revoke","cancel","replace","expire"):
            with self.subTest(action=action):
                accounts.linking.PENDING.clear()
                owner = self.device_login()
                self.link_start(owner,("google-sub","thirdparty@example.com",False),"google")
                if action=="revoke":
                    accounts.auth.revoke(owner["ticket"],by_ticket=True)
                elif action=="cancel":
                    self.assertEqual(self.device(owner,"DELETE")[0],204)
                elif action=="replace":
                    self.assertEqual(self.device(owner,"PUT","ABCDE-FG235")[0],201)
                else:
                    next(iter(accounts.linking.PENDING.values())).expires = 0
                self.assertNotIn("查看邮箱",self.submit("/email")[1].decode())
                self.mail.assert_not_called()

    def test_browser_approval_does_not_override_revoke_or_conflict(self):
        for action in ("revoke", "cancel", "taken", "existing", "registered", "expire"):
            with self.subTest(action=action):
                accounts.linking.PENDING.clear()
                self.mail.reset_mock()
                with accounts.auth.transaction() as db:
                    db.execute("DELETE FROM identities")
                owner = self.device_login()
                self.link_start(owner,("456",action+"@example.net",True))
                self.link_verify()
                self.submit("/approve")
                if action=="revoke":
                    accounts.auth.revoke(owner["token"])
                elif action=="cancel":
                    self.device(owner,"DELETE")
                elif action=="expire":
                    next(iter(accounts.linking.PENDING.values())).expires = 0
                elif action=="registered":
                    self.device_login("registered@example.net")
                else:
                    competitor = self.device_login("other@example.com") if action=="taken" else owner
                    with accounts.auth.transaction() as db:
                        db.execute("INSERT INTO identities VALUES (?,?,?)",
                                   ("github","456" if action=="taken" else "999",competitor["profile"]["id"]))
                self.assertIn(self.device(owner,"POST")[0],(401,409,410))
                with accounts.auth.transaction() as db:
                    self.assertIsNone(db.execute("SELECT 1 FROM identities WHERE user_id=? AND subject='456'",
                                                (owner["profile"]["id"],)).fetchone())

    def test_preexisting_identity_or_distinct_account_stops_before_mail(self):
        owner = self.device_login()
        other = self.device_login("other@example.net")
        with accounts.auth.transaction() as db:
            db.execute("INSERT INTO identities VALUES ('github','123',?)",(other["profile"]["id"],))
        for subject, email in [("123",""),("456","other@example.net")]:
            accounts.linking.PENDING.clear()
            self.assertIn("账号不会合并",self.link_start(owner,(subject,email,True)))
            self.assertEqual(self.device(owner,"POST")[0],409)
            self.assertEqual(self.submit("/email")[0],403)
            self.mail.assert_not_called()

    def test_link_google_with_unverified_address_requires_original_mail_and_confirmation(self):
        owner = self.device_login()
        page = self.link_start(owner,("google-sub","another@example.org",False),"google")
        self.assertIn("Google",page)
        self.assertNotIn("another@example.org",page)
        self.link_verify()
        self.submit("/approve")
        self.assertEqual(json.loads(self.device(owner,"POST")[1])["profile"]["providers"], ["google"])
        self.mail.assert_called_once()

    def test_resend_requires_a_fresh_click_and_rejects_expired_confirmation(self):
        owner = self.device_login()
        self.link_start(owner)
        page = self.submit("/email")[1]
        button = re.search(rb'name="resend" value="([^"]+)"',page)[1].decode()
        self.assertEqual(self.submit("/email")[0],403)
        self.assertEqual(self.submit("/email",resend="1")[0],403)
        self.mail.assert_called_once()
        self.mail.return_value = "654321"
        self.submit("/email",resend=button)
        self.assertEqual(self.submit("/email",resend=button)[0],403)
        self.assertEqual(self.mail.call_count,2)
        self.assertNotIn("确认绑定",self.submit("/verify",code="010234")[1].decode())
        self.assertIn("确认绑定",self.submit("/verify",code="654321")[1].decode())
        flow = next(f for f in accounts.FLOWS.values() if f.stage=="confirm")
        flow.deadline = 0
        self.assertNotIn("已确认绑定请求",self.submit("/approve")[1].decode())
        self.assertEqual(self.device(owner,"POST")[0],202)
        self.assertEqual(accounts.auth.restore(owner["token"])["profile"]["providers"],[])

    def test_conflicting_devices_cannot_claim_same_subject_or_poll_after_expiry(self):
        pending = []
        for i in range(3):
            user = self.device_login(f"user{i}@example.org")
            code = "ABCDE-FG23" + str(i+2)
            self.assertEqual(self.device(user,"PUT",code)[0],201)
            link = accounts.linking.claim(code)
            accounts.linking.check(link, "123", approve=True)
            pending.append((user,code))
        user,code = pending.pop()
        with accounts.auth.transaction() as db:
            db.execute("UPDATE sessions SET expires=0 WHERE token=?",(accounts.auth.digest(user["token"]),))
        self.assertEqual(self.device(user,"POST",code)[0],401)
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            results=list(pool.map(lambda x:self.device(x[0],"POST",x[1])[0],pending))
        self.assertEqual(sorted(results),[200,409])
        with accounts.auth.transaction() as db:
            self.assertEqual(db.execute("SELECT count(*) FROM identities").fetchone(),(1,))
            self.assertEqual(db.execute("SELECT count(*) FROM accounts").fetchone(),(3,))

if __name__=="__main__":
    unittest.main()
