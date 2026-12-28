"""Exercise history over a local HTTP listener and a disposable account database."""
import concurrent.futures
import http.client
import json
import os
from pathlib import Path
import secrets
import tempfile
import threading
import time
import unittest
from unittest.mock import patch

os.environ["STOAT_MASTER"] = secrets.token_urlsafe(32)
import accounts

CURRENT = "/v1/preferences"
HISTORY = CURRENT + "/history"
ERASE = {"X-Stoat-Confirm": "disable-and-erase"}


class HistoryTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.db = Path(temp.name) / "accounts.sqlite3"
        self.enterContext(patch.object(accounts.auth, "DB", self.db))
        self.enterContext(patch.object(accounts.stoat_sync, "DATABASE", self.db))
        accounts.auth.initialize()
        self.alice, self.bob = secrets.token_urlsafe(32), secrets.token_urlsafe(32)
        with accounts.auth.transaction() as db:
            for user, token in (("a", self.alice), ("b", self.bob)):
                db.execute("INSERT INTO accounts VALUES (?,?)", (user, user+"@example.org"))
                db.execute("INSERT INTO sessions VALUES (?,?,?)",
                           (accounts.auth.digest(token), user, int(time.time()) + 86400))
        self.server = self.enterContext(accounts.ThreadingHTTPServer(("127.0.0.1", 0), accounts.Login))
        runner = threading.Thread(target=self.server.serve_forever, args=(0.01,), daemon=True)
        runner.start()
        self.addCleanup(runner.join)
        self.addCleanup(self.server.shutdown)

    def request(self, method, path=HISTORY, body=None, token=None, etag=None, extra=None):
        connection = http.client.HTTPConnection(*self.server.server_address, timeout=5)
        try:
            headers = {"Authorization": "Bearer " + (token or self.alice), **(extra or {})}
            if etag is not None:
                headers["If-Match"] = etag
            connection.request(method, path, body, headers)
            result = connection.getresponse()
            return result.status, result.read(), result.headers.get("ETag")
        finally:
            connection.close()

    def catalog(self, token=None):
        status, body, etag = self.request("GET", token=token)
        self.assertEqual(status, 200)
        result = json.loads(body)
        self.assertEqual(set(result), {"enabled", "current_revision", "versions"})
        self.assertTrue(etag)
        return result, etag

    def enable(self, token=None):
        catalog, tag = self.catalog(token)
        self.assertFalse(catalog["enabled"])
        status, body, new = self.request("PUT", token=token, etag=tag)
        self.assertEqual(status, 200)
        self.assertTrue(json.loads(body)["enabled"])
        self.assertNotEqual(tag, new)

    def write(self, revision, ciphertext, path=CURRENT, token=None):
        headers = {"If-Match": f'"{revision - 1}"'} if revision > 1 else {"If-None-Match": "*"}
        status, _, etag = self.request("PUT", path, ciphertext, token, extra=headers)
        self.assertEqual(status, 201 if revision == 1 else 200)
        self.assertEqual(etag, f'"{revision}"')

    def count(self, user="a"):
        with accounts.auth.transaction() as db:
            return db.execute("SELECT COUNT(*) FROM preference_history WHERE account=?", (user,)).fetchone()[0]

    def test_old_clients_are_off_until_opt_in_and_no_backfill(self):
        self.write(1, secrets.token_bytes(70))
        second = secrets.token_bytes(80)
        self.write(2, second)
        accounts.auth.initialize()
        self.assertEqual(self.catalog()[0], {"enabled": False, "current_revision": 2, "versions": []})
        self.assertEqual(self.count(), 0)
        self.enable()
        self.assertEqual(self.count(), 0)
        self.write(3, secrets.token_bytes(29))
        self.assertEqual(self.request("GET", HISTORY + "/1")[0], 404)
        self.assertEqual(self.request("GET", HISTORY + "/2"), (200, second, '"2"'))
        self.assertEqual(self.request("GET", HISTORY + "/3")[0], 404)
        self.assertEqual(self.count(), 1)

    def test_upgrade_does_not_enable_history_for_existing_snapshot(self):
        with accounts.auth.transaction() as db:
            db.execute("DROP TABLE preference_history")
            db.execute("DROP TABLE history_policy")
            db.execute("INSERT INTO snapshots VALUES ('a', 77, ?)", (secrets.token_bytes(128),))
        accounts.auth.initialize()
        self.write(78, secrets.token_bytes(33))
        self.assertEqual(self.count(), 0)
        self.assertFalse(self.catalog()[0]["enabled"])

    def test_disable_requires_confirmation_and_cannot_delete_an_unseen_upload(self):
        self.enable()
        self.write(1, secrets.token_bytes(40))
        self.write(2, secrets.token_bytes(42))
        _, old = self.catalog()
        self.assertEqual(self.request("DELETE", etag=old)[0], 400)
        self.assertEqual(self.request("DELETE", extra=ERASE)[0], 428)
        latest = secrets.token_bytes(60)
        self.write(3, latest)
        self.assertEqual(self.request("DELETE", etag=old, extra=ERASE)[0], 412)
        self.assertEqual(self.count(), 2)
        _, tag = self.catalog()
        self.assertEqual(self.request("DELETE", etag=tag, extra=ERASE)[0], 200)
        self.assertEqual(self.count(), 0)
        self.assertEqual(self.request("GET", CURRENT), (200, latest, '"3"'))
        self.assertEqual(self.request("GET", HISTORY + "/1")[0], 404)
        self.enable()
        self.assertEqual(self.request("DELETE", etag=tag, extra=ERASE)[0], 412)
        self.assertEqual(self.request("PUT", HISTORY + "/1", secrets.token_bytes(60), etag='"3"')[0], 404)
        self.assertEqual(self.count(), 0)

    def test_separate_owners_and_revocation(self):
        self.enable()
        self.enable(self.bob)
        for token in (self.alice, self.bob):
            opaque = secrets.token_bytes(64)
            self.write(1, opaque, token=token)
            self.write(2, secrets.token_bytes(80), token=token)
            self.assertEqual(self.request("GET", HISTORY + "/1", token=token), (200, opaque, '"1"'))
        _, tag = self.catalog()
        self.assertEqual(self.request("DELETE", token=self.bob, etag=tag, extra=ERASE)[0], 412)
        self.assertEqual(self.request("DELETE", etag=tag, extra=ERASE)[0], 200)
        self.assertEqual(self.count(), 0)
        self.assertEqual(self.count("b"), 1)
        _, tag = self.catalog(self.bob)
        accounts.auth.revoke(self.bob)
        for method, path in (("GET", HISTORY), ("PUT", HISTORY), ("DELETE", HISTORY),
                             ("GET", HISTORY + "/1"), ("PUT", HISTORY + "/1")):
            self.assertEqual(self.request(method, path, secrets.token_bytes(40) if method=="PUT" and path!=HISTORY else None,
                                          self.bob, tag, ERASE)[0], 401)
        self.assertEqual(self.count("b"), 1)

    def test_disabling_and_later_reenabling_never_recovers_discarded_data(self):
        _, tag = self.catalog()
        self.assertEqual(self.request("PUT", body=b"false", etag=tag)[0], 400)
        self.enable()
        self.write(1, secrets.token_bytes(128))
        self.write(2, secrets.token_bytes(128))
        _, active = self.catalog()
        self.assertEqual(self.request("DELETE", etag=active, extra=ERASE)[0], 200)
        self.assertEqual(self.request("PUT", etag=tag)[0], 412)
        self.write(3, secrets.token_bytes(128))
        self.write(4, secrets.token_bytes(128))
        self.enable()
        self.write(5, secrets.token_bytes(128))
        self.assertEqual([v["revision"] for v in self.catalog()[0]["versions"]], [4])
        self.assertEqual(self.count(), 1)

    def test_bounded_and_newest_first(self):
        self.enable()
        self.assertEqual(self.catalog()[0]["current_revision"], 0)
        self.assertEqual(self.request("PUT", HISTORY+"/1", secrets.token_bytes(32),
                                      extra={"If-None-Match":"*"})[0], 400)
        for n in range(1, 30):
            self.write(n, secrets.token_bytes(256))
        versions = self.catalog()[0]["versions"]
        self.assertEqual([v["revision"] for v in versions], list(range(28, 8, -1)))
        self.assertEqual(self.count(), 20)
        self.assertEqual(self.request("GET", HISTORY+"/8")[0], 404)
        self.assertEqual(set(versions[0]), {"revision","archived_at","expires_at"})
        self.assertEqual(versions[0]["expires_at"]-versions[0]["archived_at"], 30 * 86400)

    def test_expiry_without_active_devices(self):
        self.enable()
        self.write(1, secrets.token_bytes(64))
        self.write(2, secrets.token_bytes(64))
        self.write(3, secrets.token_bytes(64))
        with accounts.auth.transaction() as db:
            db.execute("UPDATE preference_history SET archived_at=? WHERE revision=1", (int(time.time()) - 30*86400,))
        self.assertEqual(self.request("GET", HISTORY + "/1")[0], 404)
        self.assertEqual([v["revision"] for v in self.catalog()[0]["versions"]], [2])
        self.assertEqual(self.request("PUT", HISTORY+"/1", secrets.token_bytes(64), etag='"3"')[0], 404)
        self.assertEqual(self.count(), 2)
        # The server's idle tick runs without a user request.
        with accounts.AccountServer(("127.0.0.1",0),accounts.Login) as server:
            server.service_actions()
        self.assertEqual(self.count(), 1)
        self.assertEqual(self.request("GET",CURRENT)[2], '"3"')

    def test_expiry_sweeper_yields_to_writers_and_deletes_in_batches(self):
        self.enable()
        for n in range(1, 5):
            self.write(n, secrets.token_bytes(60))
        with accounts.auth.transaction() as db:
            db.execute("UPDATE preference_history SET archived_at=1")
            self.assertEqual(accounts.stoat_sync.sweep_history(), 5)
        self.assertEqual(self.count(), 3)
        with patch.object(accounts.stoat_sync, "SWEEP_BATCH", 2):
            self.assertEqual(accounts.stoat_sync.sweep_history(), 1)
            self.assertEqual(self.count(), 1)
            self.assertEqual(accounts.stoat_sync.sweep_history(), 60)
        self.assertEqual(self.count(), 0)
        self.assertEqual(self.request("GET", CURRENT)[2], '"4"')

    def test_restore_requires_fresh_etag_and_reencrypted_body(self):
        self.enable()
        first, second, restored = (secrets.token_bytes(90) for _ in range(3))
        self.write(1, first)
        self.write(2, second)
        source = HISTORY + "/1"
        self.assertEqual(self.request("PUT", source, restored)[0], 428)
        self.assertEqual(self.request("PUT", source, restored, etag='"1"')[0], 412)
        self.assertEqual(self.request("PUT", source, first, etag='"2"')[0], 400)
        self.assertEqual(self.request("PUT", source, bytes(28), etag='"2"')[0], 413)
        self.assertEqual(self.request("PUT", source, bytes(16384+29), etag='"2"')[0], 413)
        self.write(3, restored, source)
        self.assertEqual(self.request("GET", CURRENT), (200, restored, '"3"'))
        self.assertEqual(self.request("GET", source), (200, first, '"1"'))
        self.assertEqual(self.request("GET", HISTORY+"/2"), (200, second, '"2"'))
        self.assertEqual(self.request("PUT", source, restored, etag='"2"')[0], 412)
        self.assertEqual(self.count(), 2)

    def test_concurrent_and_failed_updates_leave_consistent_archive(self):
        self.enable()
        first = secrets.token_bytes(80)
        self.write(1, first)
        with concurrent.futures.ThreadPoolExecutor(2) as pool:
            results = list(pool.map(lambda _: self.request("PUT",CURRENT,secrets.token_bytes(80),etag='"1"')[0],
                                    range(2)))
        self.assertEqual(sorted(results), [200,412])
        self.assertEqual(self.request("GET", HISTORY + "/1"), (200, first, '"1"'))
        with accounts.auth.transaction() as db:
            db.execute("""CREATE TRIGGER simulate_disk_error BEFORE INSERT ON preference_history
                          BEGIN SELECT RAISE(ABORT,'injected failure'); END""")
        original = self.request("GET", CURRENT)
        self.assertEqual(self.request("PUT",CURRENT,secrets.token_bytes(80),etag='"2"')[0],503)
        self.assertEqual(self.request("GET", CURRENT), original)
        self.assertEqual(self.count(), 1)

    def test_failed_erasure_also_rolls_back_policy(self):
        self.enable()
        self.write(1, secrets.token_bytes(32))
        self.write(2, secrets.token_bytes(32))
        before, tag = self.catalog()
        with accounts.auth.transaction() as db:
            db.execute("""CREATE TRIGGER simulate_disk_error BEFORE DELETE ON preference_history
                          BEGIN SELECT RAISE(ABORT,'injected failure'); END""")
        self.assertEqual(self.request("DELETE", etag=tag, extra=ERASE)[0], 503)
        self.assertEqual(self.catalog(), (before, tag))

    def test_reject_unexpected_paths(self):
        for path in (HISTORY + "/",HISTORY + "/0",HISTORY + "/01",HISTORY + "/1?other=a", HISTORY + "/a/2"):
            self.assertEqual(self.request("GET",path)[0],404)
            self.assertEqual(self.request("PUT",path,secrets.token_bytes(40),etag='"1"')[0],404)
        self.assertEqual(self.request("DELETE",CURRENT)[0],404)
