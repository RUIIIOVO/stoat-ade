"""Local relay admission. Keep existing leases usable when the table is full."""
import http.client
import sqlite3
import tempfile
import threading
import time
import unittest
from contextlib import closing
from pathlib import Path
from unittest.mock import patch

import stoat_sync as permits


class PermitTests(unittest.TestCase):
    def setUp(self):
        temp = self.enterContext(tempfile.TemporaryDirectory())
        self.path = Path(temp) / "permits.sqlite3"
        self.enterContext(patch.object(permits, "DATABASE", self.path))
        self.enterContext(patch.object(permits, "MAX_PERMITS", 2))
        self.clock = self.enterContext(patch.object(permits, "time"))
        self.clock.monotonic.return_value = 0
        self.clock.time.return_value = 1_800_000_000
        permits.initialize()
        self.server = self.enterContext(permits.PermitServer(("127.0.0.1", 0), permits.Preferences))
        self.server.service_actions()

    def run_server(self):
        thread = threading.Thread(target=self.server.serve_forever, args=(0.01,), daemon=True)
        thread.start()
        self.addCleanup(thread.join)
        self.addCleanup(self.server.shutdown)

    def request(self, path, name):
        with closing(http.client.HTTPConnection(*self.server.server_address, timeout=3)) as conn:
            conn.request("POST", path, headers={"X-Iroh-Endpoint-Id": name * 64})
            response = conn.getresponse()
            return response.status, response.read()

    def test_expiry_and_renewal_at_capacity(self):
        self.run_server()
        self.assertEqual(self.request("/v1/relay", "a"), (204, b""))
        self.clock.time.return_value += 10
        self.assertEqual(self.request("/v1/relay", "b"), (204, b""))
        self.assertEqual(self.request("/v1/relay", "c"), (429, b""))
        self.clock.time.return_value += 43200
        self.assertEqual(self.request("/v1/relay", "b"), (204, b""))
        self.clock.time.return_value += 43190
        # No sweep has run. Access still expires exactly on time and the slot is reusable.
        self.assertEqual(self.request("/internal/allowed", "a"), (200, b"false"))
        self.assertEqual(self.request("/internal/allowed", "b"), (200, b"true"))
        self.assertEqual(self.request("/v1/relay", "c"), (204, b""))
        self.assertEqual(self.request("/v1/relay", "d"), (429, b""))

    def test_idle_sweep_retries_a_busy_database(self):
        now = self.clock.time.return_value
        with closing(sqlite3.connect(self.path)) as db:
            db.executemany("INSERT INTO permits VALUES (?,?)", [(b"a", now), (b"b", now+1)])
            db.commit()
            db.execute("BEGIN IMMEDIATE")
            self.clock.monotonic.return_value += 61
            self.server.service_actions()
            db.rollback()
            # A busy writer must not cause every request to retry the sweep.
            self.server.service_actions()
            self.assertEqual(db.execute("SELECT COUNT(*) FROM permits").fetchone()[0], 2)
            self.clock.monotonic.return_value += 6
            self.server.service_actions()
            self.assertEqual(db.execute("SELECT device FROM permits").fetchall(), [(b"b",)])

    def test_idle_server_expires_entries_without_network_requests(self):
        with closing(sqlite3.connect(self.path)) as db:
            db.execute("INSERT INTO permits VALUES (?,?)", (b"d", self.clock.time.return_value))
            db.commit()
            self.clock.monotonic.return_value += 61
            self.run_server()
            deadline = time.monotonic() + 2
            while db.execute("SELECT 1 FROM permits").fetchone():
                self.assertLess(time.monotonic(), deadline)
                time.sleep(0.02)
