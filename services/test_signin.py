"""Exercise the browser/app handoff using an isolated database and an in-memory mail sink."""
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
    def test_browser_to_device(self):
        proof = secrets.token_urlsafe(32)
        challenge = accounts.auth.digest(proof)
        with tempfile.TemporaryDirectory() as temp, patch.object(accounts.auth, "DB", Path(temp)/"db"), \
                patch.object(accounts.auth, "configured", return_value=True), \
                patch.object(accounts.auth, "send_otp", return_value="010234"), \
                patch.object(accounts.stoat_sync, "DATABASE", Path(temp)/"db"), \
                accounts.ThreadingHTTPServer(("127.0.0.1", 0), accounts.Login) as server:
            accounts.auth.initialize()
            runner = threading.Thread(target=server.serve_forever, daemon=True)
            runner.start()
            cookie = {}
            def request(method, path, body=None, headers=None):
                client = http.client.HTTPConnection(*server.server_address, timeout=3)
                client.request(method, path, body, headers or {})
                result = client.getresponse()
                if result.getheader("Set-Cookie"):
                    cookie["Cookie"] = result.getheader("Set-Cookie").split(";")[0]
                content = result.read()
                client.close()
                return result.status, content
            try:
                status,page = request("GET", "/login?request="+challenge)
                self.assertEqual(status,200)
                csrf = re.search(rb'name="csrf" value="([^"]+)"',page)[1].decode()
                def submit(path, **kw):
                    return request("POST",path,urllib.parse.urlencode(dict(csrf=csrf, **kw)),
                                   dict(cookie,Origin=accounts.auth.ORIGIN))
                def exchange():
                    return request("POST","/v1/session",headers={"Authorization":"Bearer "+proof})
                self.assertEqual(exchange()[0],202)
                self.assertEqual(submit("/email",email="person@example.org")[0],200)
                submit("/verify",code="000000")
                self.assertEqual(submit("/approve")[0],403)
                self.assertIn(challenge[:8].upper().encode(),submit("/verify",code="010234")[1])
                self.assertEqual(submit("/approve")[0],200)
                status,response = exchange()
                self.assertEqual(status,200)
                self.assertEqual(exchange()[0],202)
                token = json.loads(response)["token"]
                auth = {"Authorization":"Bearer "+token}
                path="/v1/preferences"
                self.assertEqual(request("GET",path)[0],401)
                self.assertEqual(request("GET",path,headers=auth)[0],404)
                data=secrets.token_bytes(96)
                self.assertEqual(request("PUT",path,data,{**auth,"If-None-Match":"*"})[0],201)
                self.assertEqual(request("GET",path,headers=auth),(200,data))
                self.assertEqual(request("PUT",path,data,{**auth,"If-Match":'"1"'})[0],200)
                self.assertEqual(request("PUT",path,data,{**auth,"If-Match":'"1"'})[0],412)
                self.assertEqual(request("DELETE","/v1/session",headers=auth)[0],204)
                self.assertEqual(request("GET",path,headers=auth)[0],401)
            finally:
                server.shutdown()
                runner.join()


if __name__=="__main__":
    unittest.main()
