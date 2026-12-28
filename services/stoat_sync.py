"""Local relay permits and the shared HTTP storage handler. Bind behind HTTPS only."""
import hashlib
import os
from pathlib import Path
import re
import sqlite3
import time
from contextlib import closing
from http.server import BaseHTTPRequestHandler, HTTPServer

DATABASE = Path(os.environ.get("STATE_DIRECTORY", ".")) / "preferences.sqlite3"
MAX_ACCOUNTS = 10000
MAX_BYTES = 16384 + 28


def initialize():
    with closing(sqlite3.connect(DATABASE)) as db:
        db.execute("CREATE TABLE IF NOT EXISTS permits (device BLOB PRIMARY KEY, expires INTEGER NOT NULL) WITHOUT ROWID")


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
            if row and row[0] > now + 43200:
                return self.respond(204)
            db.execute("DELETE FROM permits WHERE expires<=?", (now,))
            if not row and db.execute("SELECT count(*) FROM permits").fetchone()[0] >= 1024:
                return self.respond(429)
            db.execute("INSERT OR REPLACE INTO permits VALUES (?,?)", (key, now + 86400))
        self.respond(204)

    def do_GET(self):
        with closing(sqlite3.connect(DATABASE)) as db:
            db.execute("BEGIN")
            account = self.account(db)
            if not account:
                return
            row = db.execute("SELECT revision,ciphertext FROM snapshots WHERE account=?", (account,)).fetchone()
        if row is None:
            return self.respond(404)
        self.respond(200, *row)

    def do_PUT(self):
        size = self.headers.get("Content-Length", "")
        if not re.fullmatch("[0-9]{1,5}", size) or not 28 < int(size) <= MAX_BYTES:
            return self.respond(413)
        data = self.rfile.read(int(size))
        if len(data) != int(size):
            return self.respond(400)
        create = self.headers.get("If-None-Match") == "*"
        match = self.headers.get("If-Match")
        if create and match is not None:
            return self.respond(400)
        with closing(sqlite3.connect(DATABASE)) as db, db:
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
                version = 1
            else:
                if not re.fullmatch(r'"[1-9][0-9]{0,14}"', match or ""):
                    return self.respond(428)
                previous = int(match[1:-1])
                cursor = db.execute("UPDATE snapshots SET revision=revision+1,ciphertext=? WHERE account=? AND revision=?",
                                    (data, account, previous))
                version = previous + 1
            if cursor.rowcount != 1:
                return self.respond(412)
        self.respond(201 if create else 200, version)


if __name__ == "__main__":
    os.umask(0o077)
    initialize()
    HTTPServer(("127.0.0.1", 18741), Preferences).serve_forever()
