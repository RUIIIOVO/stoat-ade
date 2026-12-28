"""Exercise browser and native handoff with a disposable DB and local mail sink."""
import http.client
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
                self.cookie["Cookie"] = result.getheader("Set-Cookie").split(";")[0]
            return result.status, result.read()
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

    def test_bilingual_login_status_and_no_third_party_page_requests(self):
        for locale, notice in (("zh-CN", "Google 登录处于测试阶段"), ("en", "Google sign-in is in testing")):
            status, page = self.request("GET", "/login?request=" + self.challenge, headers={"Accept-Language":locale})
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
        self.submit("/email",resend="1",email="changed@example.org")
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


if __name__=="__main__":
    unittest.main()
