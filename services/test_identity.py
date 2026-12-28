import concurrent.futures
import os
from pathlib import Path
import secrets
import tempfile
import time
import unittest
from unittest.mock import patch

os.environ["STOAT_MASTER"] = secrets.token_urlsafe(32)
import identity as auth


class IdentityTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        db = patch.object(auth, "DB", Path(temp.name)/"db")
        db.start()
        self.addCleanup(db.stop)
        self.enterContext(patch.object(auth, "_APPROVALS", {}))
        auth.initialize()

    def approve(self, claim, verified=False):
        proof = secrets.token_urlsafe(32)
        auth.approve(auth.digest(proof), claim, verified)
        issued = auth.redeem(proof)
        auth.revoke(issued["token"])
        return issued["profile"]["id"]

    @patch.dict(os.environ, {"MAIL_PROVIDER":"tencent", "MAIL_LIMIT":"1", "SES_SECRET_ID":"fixture",
                             "SES_SECRET_KEY":"fixture", "SES_FROM":"no-reply@example.org", "SES_TEMPLATE_ID":"1"})
    @patch.object(auth.tencent_mail, "deliver", side_effect=TimeoutError)
    def test_mail_budget_reserves_before_delivery_even_on_timeout(self, deliver):
        with self.assertRaises(TimeoutError):
            auth.send_otp("first@example.org")
        with self.assertRaises(auth.Denied):
            auth.send_otp("other@example.org")
        deliver.assert_called_once()

    @patch.dict(os.environ, {"MAIL_PROVIDER":"tencent", "MAIL_LIMIT":"900", "SES_SECRET_ID":"fixture",
                             "SES_SECRET_KEY":"fixture", "SES_FROM":"no-reply@example.org", "SES_TEMPLATE_ID":"1"})
    @patch.object(auth.tencent_mail, "deliver")
    def test_rolling_daily_mail_budget_and_per_address_limit(self, deliver):
        now = int(time.time())
        with auth.transaction() as db:
            db.executemany("INSERT INTO sent VALUES (?, ?)", [("day", now)]*500)
        with patch.object(auth.time, "time", return_value=now):
            with self.assertRaises(auth.Denied):
                auth.send_otp("first@example.org")
        deliver.assert_not_called()
        with patch.object(auth.time, "time", return_value=now+86401):
            auth.send_otp("first@example.org")
            with self.assertRaises(auth.Denied):
                auth.send_otp("first@example.org")
        deliver.assert_called_once()
        with auth.transaction() as db:
            db.executemany("INSERT INTO sent VALUES (?, ?)", [("old", now)]*399)
        with patch.object(auth.time, "time", return_value=now + 2*86400):
            with self.assertRaises(auth.Denied):
                auth.send_otp("other@example.org")
        deliver.assert_called_once()

    def test_same_email_cannot_silently_link_existing_account(self):
        user = self.approve(auth.Claim("Person@Example.com"), True)
        google = auth.propose("google", "g", "person@example.com", True)
        self.assertTrue(google.needs_code)
        with self.assertRaises(auth.Denied):
            self.approve(google)
        self.assertEqual(user, self.approve(google, True))
        self.approve(auth.Claim("changed@example.org"), True)
        changed = auth.propose("google", "g", "changed@example.org", True)
        self.assertEqual(changed.email, "person@example.com")
        self.assertEqual(user, self.approve(changed))
        self.assertEqual(user, self.approve(auth.propose("github", "123", "person@example.com", True), True))
        with self.assertRaises(auth.Denied):
            self.approve(auth.propose("github", "456", "person@example.com", True), True)

    def test_social_first_then_mail_and_racing_signup(self):
        email = "p@gmail.com"
        google = auth.propose("google", "1", email, True)
        self.assertFalse(google.needs_code)
        competing = auth.propose("github", "123", email, True)
        user = self.approve(google)
        self.assertEqual(self.approve(auth.Claim(email), True), user)
        with self.assertRaises(auth.Denied):
            self.approve(competing)
        self.assertTrue(auth.propose("google", "2", "user@example.org", False).needs_code)
        self.assertNotEqual(user, self.approve(auth.Claim("p+other@gmail.com"), True))

    def test_concurrent_email_registrations_share_one_user(self):
        with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
            users = list(pool.map(lambda _: self.approve(auth.Claim("u@example.org"), True), range(5)))
        self.assertEqual(len(set(users)), 1)
        with auth.transaction() as db:
            self.assertEqual(db.execute("SELECT count(*) FROM accounts").fetchone()[0], 1)

    def test_subject_cannot_rebind_between_callback_and_approval(self):
        one = auth.propose("github", "123", "first@example.org", True)
        two = auth.propose("github", "123", "second@example.org", True)
        user = self.approve(one)
        with self.assertRaises(auth.Denied):
            self.approve(two, True)
        self.assertEqual(user, self.approve(auth.propose("github", "123", "", False)))

    def test_untrusted_claim_requires_current_mailbox_proof(self):
        for claim in [auth.Claim("u@example.com"), auth.propose("google", "s", "u@example.com", False)]:
            with self.assertRaises(auth.Denied):
                self.approve(claim)
        self.assertIsNone(auth.propose("github", "1", "a@users.noreply.github.com", True))
        self.assertIsNone(auth.propose("github", "1", "", False))

    def test_grant_is_one_use_and_bound_to_device(self):
        proof = secrets.token_urlsafe(32)
        auth.approve(auth.digest(proof), auth.Claim("user@example.com"), True)
        self.assertIsNone(auth.redeem(secrets.token_urlsafe(32)))
        issued = auth.redeem(proof)
        user = issued["profile"]["id"]
        with self.assertRaises(auth.Denied):
            auth.redeem(proof)
        with self.assertRaises(auth.Denied):
            auth.approve(auth.digest(proof), auth.Claim("other@example.com"), True)
        with auth.transaction() as db:
            self.assertEqual(db.execute("SELECT count(*) FROM accounts").fetchone()[0], 1)
        restored = auth.restore(issued["token"])
        self.assertEqual(restored["profile"]["id"], user)
        self.assertEqual(restored["profile"]["email_hint"], "u***@example.com")
        self.assertNotIn("token", restored)
        self.assertNotIn("ticket", restored)
        self.assertEqual(restored["key"], issued["key"])
        self.assertEqual(restored["ticket_hash"], auth.digest(issued["ticket"]))
        self.assertIsNone(auth.restore(issued["ticket"]))
        auth.revoke(issued["ticket"], by_ticket=True)
        self.assertIsNone(auth.restore(issued["token"]))
        auth.revoke(issued["ticket"], by_ticket=True)

    def test_consumption_rechecks_competing_verified_subjects_atomically(self):
        first, second = (secrets.token_urlsafe(32) for _ in range(2))
        for proof, provider in [(first,"google"),(second,"github")]:
            claim = auth.propose(provider,provider+"-subject","owner@example.org",True)
            auth.approve(auth.digest(proof),claim,False)
        def consume(proof):
            try:
                return auth.redeem(proof) is not None
            except auth.Denied:
                return False
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            self.assertEqual(sorted(pool.map(consume, [first, second])),[False,True])
        for proof in (first,second):
            with self.assertRaises(auth.Denied):
                auth.redeem(proof)
        with auth.transaction() as db:
            for table in ("accounts","sessions","identities","revocations"):
                self.assertEqual(db.execute("SELECT count(*) FROM "+table).fetchone()[0],1)

    def test_expired_or_interrupted_approval_never_writes_identity(self):
        for reason in ("expiry","restart","cancel"):
            proof = secrets.token_urlsafe(32)
            now = int(time.time())
            with patch.object(auth.time,"time",return_value=now):
                auth.approve(auth.digest(proof),auth.Claim("person@example.org"),True)
            if reason=="restart":
                auth._APPROVALS.clear()
            elif reason=="cancel":
                auth.cancel_login(proof)
            with patch.object(auth.time,"time",return_value=now + (auth.GRANT_TTL if reason=="expiry" else 0)):
                with self.assertRaises(auth.Denied):
                    auth.redeem(proof)
            with auth.transaction() as db:
                self.assertEqual(db.execute("SELECT count(*) FROM accounts").fetchone(),(0,))

    def test_legacy_grant_is_still_one_use(self):
        user = self.approve(auth.Claim("legacy@example.net"),True)
        proof = secrets.token_urlsafe(32)
        now = int(time.time())
        with auth.transaction() as db:
            db.execute("INSERT INTO grants VALUES (?,?,?)",(auth.digest(proof),user,now+90))
            db.execute("INSERT INTO finished_logins VALUES (?,?)",(auth.digest(proof),now+600))
        self.assertEqual(auth.redeem(proof)["profile"]["id"],user)
        with self.assertRaises(auth.Denied):
            auth.redeem(proof)

    def test_sessions_are_independent_and_expiry_is_absolute(self):
        now = int(time.time())
        with patch.object(auth.time, "time", return_value=now):
            sessions = []
            for _ in range(2):
                proof = secrets.token_urlsafe(32)
                auth.approve(auth.digest(proof), auth.Claim("test@example.org"), True)
                sessions.append(auth.redeem(proof))
        first, second = sessions
        self.assertEqual(first["key"], second["key"])
        self.assertNotEqual(first["ticket"], second["ticket"])
        auth.revoke(first["token"])
        self.assertIsNone(auth.restore(first["token"]))
        expires = now + auth.SESSION_TTL
        with patch.object(auth.time, "time", return_value=expires-1):
            self.assertEqual(auth.restore(second["token"])["expires_in"], 1)
        with patch.object(auth.time, "time", return_value=expires):
            self.assertIsNone(auth.restore(second["token"]))
            self.approve(auth.Claim("other@example.org"), True)
        with auth.transaction() as db:
            self.assertEqual(db.execute("SELECT count(*) FROM revocations").fetchone()[0], 0)

    def test_legacy_sessions_and_settings_survive_upgrade(self):
        token = secrets.token_urlsafe(32)
        with auth.transaction() as db:
            db.execute("DROP TABLE revocations")
            db.execute("DROP TABLE finished_logins")
            db.execute("INSERT INTO accounts VALUES ('legacy','old@example.com')")
            db.execute("INSERT INTO sessions VALUES (?,?,?)", (auth.digest(token), "legacy", int(time.time())+100))
            db.execute("INSERT INTO snapshots VALUES ('legacy',7,?)", (b"opaque",))
        auth.initialize()
        auth.initialize()
        self.assertLessEqual(auth.restore(token)["expires_in"], 100)
        with auth.transaction() as db:
            self.assertEqual(auth.identify(db,token), "legacy")
            self.assertEqual(db.execute("SELECT revision,ciphertext FROM snapshots").fetchone(), (7,b"opaque"))
        auth.revoke(token)
        self.assertIsNone(auth.restore(token))

    @patch.object(auth, "_google_claims")
    def test_google_nonce_and_mail_authority(self, verify):
        nonce = secrets.token_urlsafe(32)
        claims = dict(sub="sub", email="person@other.org", email_verified=True, nonce=nonce)
        verify.return_value = claims
        self.assertEqual(auth.google_profile("token",nonce,"app"), ("sub","person@other.org",False))
        verify.assert_called_once_with("token","app")
        claims["hd"] = "other.org"
        self.assertTrue(auth.google_profile("token",nonce,"app")[2])
        claims["email_verified"] = False
        self.assertFalse(auth.google_profile("token",nonce,"app")[2])
        with self.assertRaises(auth.Denied):
            auth.google_profile("token","different","app")
        claims["azp"] = "unrelated"
        with self.assertRaises(auth.Denied):
            auth.google_profile("token",nonce,"app")

    @patch.object(auth, "_github_get")
    def test_github_private_primary_and_missing_address(self, get):
        user = {"id":123,"login":"renamable","email":"profile@example.com"}
        rows = [{"email":"secondary@example.org","primary":False,"verified":True},
                {"email":"private@example.org","primary":True,"verified":True,"visibility":"private"}]
        get.side_effect = [user, rows]
        self.assertEqual(auth.github_profile("access"), ("123","private@example.org",True))
        rows[1]["verified"] = False
        get.side_effect = [user,rows]
        self.assertEqual(auth.github_profile("access"), ("123","",False))
        self.approve(auth.Claim("target@example.org","github","123"), True)
        get.side_effect = [user]
        self.assertEqual(auth.github_profile("access"), ("123","",False))


if __name__=="__main__":
    unittest.main()
