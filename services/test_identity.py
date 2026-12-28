import os
import secrets
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

os.environ["STOAT_MASTER"] = secrets.token_urlsafe(32)
import identity as auth


class IdentityTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.db = patch.object(auth, "DB", Path(self.temp.name)/"db")
        self.db.start()
        self.addCleanup(self.db.stop)
        auth.initialize()

    def login(self, provider, subject, email, verified=False):
        return auth.approve(secrets.token_hex(32),provider,subject,email,verified)

    def test_same_email_cannot_silently_link_existing_account(self):
        user = self.login(None,None,"Person@Example.com",True)
        self.assertEqual(auth.needs_code("google","g","person@example.com",True),("person@example.com",True))
        with self.assertRaises(auth.Denied):
            self.login("google","g","person@example.com")
        self.assertEqual(user,self.login("google","g","person@example.com",True))
        self.assertEqual(auth.needs_code("google","g","changed@example.org",True),("person@example.com",False))
        self.assertEqual(user,self.login("github","123","person@example.com",True))
        with self.assertRaises(auth.Denied):
            self.login("github","456","person@example.com",True)

    def test_social_first_then_mail_and_racing_signup(self):
        email="p@gmail.com"
        self.assertFalse(auth.needs_code("google","1",email,True)[1])
        user=self.login("google","1",email)
        self.assertEqual(self.login(None,None,email,True),user)
        with self.assertRaises(auth.Denied):
            self.login("github","aaa",email)
        self.assertTrue(auth.needs_code("google","2","user@example.org",False)[1])
        self.assertNotEqual(user,self.login(None,None,"p+other@gmail.com",True))

    def test_grant_is_one_use_and_bound_to_device(self):
        proof=secrets.token_urlsafe(32)
        user=auth.approve(auth.digest(proof),None,None,"user@example.com",True)
        self.assertIsNone(auth.redeem(secrets.token_urlsafe(32)))
        token=auth.redeem(proof)["token"]
        self.assertIsNone(auth.redeem(proof))
        self.assertEqual(auth.identify(token),user)
        auth.identify(token,logout=True)
        self.assertIsNone(auth.identify(token))


if __name__=="__main__":
    unittest.main()
