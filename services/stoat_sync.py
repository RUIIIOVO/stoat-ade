"""Local relay permits and the shared HTTP storage handler. Bind behind HTTPS only."""
import hashlib
import json
import os
from pathlib import Path
import re
import sqlite3
import time
from contextlib import closing
from http.server import BaseHTTPRequestHandler, HTTPServer

DATABASE = Path(os.environ.get("STATE_DIRECTORY", ".")) / "preferences.sqlite3"
MAX_PERMITS = 1024
LEASE_SECONDS = 24 * 3600
MAX_ACCOUNTS = 10000
MAX_BYTES = 16384 + 28
HISTORY = "/v1/preferences/history"
PREFERENCE_PATH = re.compile(r"/v1/preferences(?:/history(?:/([1-9][0-9]{0,14}))?)?")
HISTORY_LIMIT = 20
HISTORY_AGE = 30 * 86400
SWEEP_BATCH = 128


def sweep_history():
    """Return seconds until the next pass. Reads also enforce the exact deadline."""
    try:
        with closing(sqlite3.connect(DATABASE, timeout=0)) as db, db:
            db.execute("PRAGMA secure_delete=ON")
            deleted = db.execute(
                "DELETE FROM preference_history WHERE rowid IN "
                "(SELECT rowid FROM preference_history WHERE archived_at<=? ORDER BY archived_at LIMIT ?)",
                (int(time.time()) - HISTORY_AGE, SWEEP_BATCH)).rowcount
        return 1 if deleted == SWEEP_BATCH else 60
    except sqlite3.Error:
        return 5  # Busy, or temporarily unable to write. Do not block the service.


def catalog(db, account):
    row = db.execute("SELECT enabled,generation FROM history_policy WHERE account=?", (account,)).fetchone()
    enabled, generation = row or (0, 0)
    head = db.execute("SELECT revision FROM snapshots WHERE account=?", (account,)).fetchone()
    revision = head[0] if head else 0
    versions = []
    if enabled:
        rows = db.execute(
            "SELECT revision,archived_at FROM preference_history WHERE account=? AND archived_at>? "
            "ORDER BY revision DESC LIMIT ?", (account, int(time.time()) - HISTORY_AGE, HISTORY_LIMIT))
        versions = [dict(revision=n, archived_at=at, expires_at=at + HISTORY_AGE) for n, at in rows]
    # Bind confirmations to the account as well as the displayed versions.
    scope = f"{account}:{generation}:{revision}:{len(versions)}"
    tag = "history-" + hashlib.sha256(scope.encode()).hexdigest()
    return tag, dict(enabled=bool(enabled), current_revision=revision, versions=versions)


def past_snapshot(db, account, revision):
    return db.execute(
        "SELECT revision,ciphertext FROM preference_history JOIN history_policy USING(account) "
        "WHERE account=? AND revision=? AND enabled=1 AND archived_at>?",
        (account, revision, int(time.time()) - HISTORY_AGE)).fetchone()


def replace_snapshot(db, account, previous, data, source):
    """Replace and retire the previous ciphertext in the caller's write transaction."""
    current = db.execute(
        "SELECT s.ciphertext,p.enabled FROM snapshots s LEFT JOIN history_policy p USING(account) "
        "WHERE s.account=? AND s.revision=?", (account, previous)).fetchone()
    if current is None:
        return 412
    if source:
        past = past_snapshot(db, account, source)
        if past is None:
            return 404
        # Old ciphertext is authenticated with its old revision. A confirmed
        # restore must upload a newly sealed document for previous + 1.
        if data == past[1]:
            return 400
    db.execute("UPDATE snapshots SET revision=revision+1,ciphertext=? WHERE account=?", (data, account))
    if current[1]:
        db.execute("INSERT INTO preference_history VALUES (?,?,?,?)",
                   (account, previous, int(time.time()), current[0]))
        db.execute(
            "DELETE FROM preference_history WHERE account=? AND revision IN "
            "(SELECT revision FROM preference_history WHERE account=? ORDER BY revision DESC LIMIT -1 OFFSET ?)",
            (account, account, HISTORY_LIMIT))
    return 200


def initialize():
    with closing(sqlite3.connect(DATABASE)) as db:
        db.execute("CREATE TABLE IF NOT EXISTS permits (device BLOB PRIMARY KEY, expires INTEGER NOT NULL) WITHOUT ROWID")


def purge_permits(db, now):
    db.execute("PRAGMA secure_delete=ON")
    db.execute("DELETE FROM permits WHERE expires<=?", (now,))


class PermitServer(HTTPServer):
    # Called by serve_forever on traffic and idle intervals. At most
    # MAX_PERMITS rows exist. Never wait for a writer on the accept loop.
    next_sweep = 0

    def service_actions(self):
        now = time.monotonic()
        if now < self.next_sweep:
            return
        try:
            with closing(sqlite3.connect(DATABASE, timeout=0)) as db, db:
                purge_permits(db, int(time.time()))
            self.next_sweep = now + 60
        except sqlite3.Error:
            self.next_sweep = now + 5


class Preferences(BaseHTTPRequestHandler):
    server_version = "Stoat"
    sys_version = ""

    def log_message(self, *args):
        pass

    def setup(self):
        self.request.settimeout(5)
        super().setup()

    def respond(self, status, version=None, data=b"", mime="application/octet-stream"):
        self.send_response(status)
        self.send_header("Content-Type", mime)
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(data)))
        if version is not None:
            self.send_header("ETag", f'"{version}"')
        self.end_headers()
        self.wfile.write(data)

    def handle_one_request(self):
        try:
            super().handle_one_request()
        except sqlite3.Error:
            self.respond(503)

    def account(self, db):
        # The relay-only listener has no account API.
        self.respond(404)
        return None

    def do_POST(self):
        # Anonymous relay enrollment is independent of account access. Iroh
        # verifies endpoint ownership before its local authorization callback.
        if self.path not in ("/v1/relay", "/internal/allowed"):
            return self.respond(404)
        identity = self.headers.get("X-Iroh-Endpoint-Id", "")
        if not re.fullmatch("[0-9a-f]{64}", identity):
            return self.respond(400)
        key = hashlib.sha256(identity.encode()).digest()
        now = int(time.time())
        with closing(sqlite3.connect(DATABASE)) as db, db:
            row = db.execute("SELECT expires FROM permits WHERE device=?", (key,)).fetchone()
            if self.path == "/internal/allowed":
                return self.respond(200, data=b"true" if row and row[0] > now else b"false")
            if row and row[0] > now + LEASE_SECONDS // 2:
                return self.respond(204)
            # Keep renewals available at capacity. A new device can reclaim
            # an expired slot immediately, even before the next idle sweep.
            if not row and db.execute("SELECT COUNT(*) FROM permits").fetchone()[0] >= MAX_PERMITS:
                purge_permits(db, now)
                if db.execute("SELECT COUNT(*) FROM permits").fetchone()[0] >= MAX_PERMITS:
                    return self.respond(429)
            db.execute("INSERT OR REPLACE INTO permits VALUES (?,?)", (key, now + LEASE_SECONDS))
        self.respond(204)

    def manage_history(self, enable):
        with closing(sqlite3.connect(DATABASE)) as db, db:
            db.execute("PRAGMA secure_delete=ON")
            db.execute("BEGIN IMMEDIATE")
            account = self.account(db)
            if not account:
                return
            if self.headers.get("Content-Length", "0") != "0" or self.headers.get("Transfer-Encoding"):
                return self.respond(400)
            if not enable and self.headers.get_all("X-Stoat-Confirm") != ["disable-and-erase"]:
                return self.respond(400)
            tags = self.headers.get_all("If-Match", [])
            if len(tags) != 1:
                return self.respond(428)
            tag, view = catalog(db, account)
            if tags[0] != f'"{tag}"' or view["enabled"] == enable:
                return self.respond(412)
            db.execute(
                "INSERT INTO history_policy VALUES (?,?,1) ON CONFLICT(account) DO UPDATE "
                "SET enabled=excluded.enabled, generation=generation+1", (account, int(enable)))
            if not enable:
                db.execute("DELETE FROM preference_history WHERE account=?", (account,))
            tag, view = catalog(db, account)
        self.respond(200, tag, json.dumps(view).encode(), "application/json")

    def do_GET(self):
        with closing(sqlite3.connect(DATABASE)) as db:
            db.execute("BEGIN")
            account = self.account(db)
            if not account:
                return
            source = PREFERENCE_PATH.fullmatch(self.path)[1]
            if self.path == HISTORY:
                tag, view = catalog(db, account)
            elif source:
                row = past_snapshot(db, account, int(source))
            else:
                row = db.execute("SELECT revision,ciphertext FROM snapshots WHERE account=?", (account,)).fetchone()
        if self.path == HISTORY:
            return self.respond(200, tag, json.dumps(view).encode(), "application/json")
        if row is None:
            return self.respond(404)
        self.respond(200, *row)

    def do_PUT(self):
        route = PREFERENCE_PATH.fullmatch(self.path)
        if not route:
            return self.respond(404)
        if self.path == HISTORY:
            return self.manage_history(enable=True)
        size = self.headers.get("Content-Length", "")
        if not re.fullmatch("[0-9]{1,5}", size) or not 28 < int(size) <= MAX_BYTES:
            return self.respond(413)
        data = self.rfile.read(int(size))
        if len(data) != int(size):
            return self.respond(400)
        create = self.headers.get_all("If-None-Match", []) == ["*"]
        match = self.headers.get("If-Match")
        if self.headers.get("If-None-Match") is not None and (not create or match is not None or route[1]):
            return self.respond(400)
        with closing(sqlite3.connect(DATABASE)) as db, db:
            db.execute("PRAGMA secure_delete=ON")
            db.execute("BEGIN IMMEDIATE")
            # Revalidate after the body arrives. Sign-out and mutation must
            # be serialized even when a previously issued upload was delayed.
            account = self.account(db)
            if not account:
                return
            if create:
                if db.execute("SELECT count(*) FROM snapshots").fetchone()[0] >= MAX_ACCOUNTS:
                    return self.respond(503)
                cursor = db.execute("INSERT OR IGNORE INTO snapshots VALUES (?,1,?)", (account, data))
                if cursor.rowcount != 1:
                    return self.respond(412)
                version = 1
            else:
                if len(self.headers.get_all("If-Match", [])) != 1 or not re.fullmatch(r'"[1-9][0-9]{0,14}"', match or ""):
                    return self.respond(428)
                previous = int(match[1:-1])
                version = previous + 1
                if version >= 10**15:
                    return self.respond(409)
                status = replace_snapshot(db, account, previous, data, int(route[1] or 0))
                if status != 200:
                    return self.respond(status)
        self.respond(201 if create else 200, version)


if __name__ == "__main__":
    os.umask(0o077)
    initialize()
    PermitServer(("127.0.0.1", 18741), Preferences).serve_forever(poll_interval=5)
