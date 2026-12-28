#!/usr/bin/env python3
"""Run a temporary loopback-only Stoat relay on a known Linux SSH host.

This process owns the SSH port forward. Import the two different profiles
while it is running. Ctrl+C or expiry stops the relay. Nothing is installed.
"""

import argparse
import base64
import contextlib
import hashlib
import io
import json
import os
from pathlib import Path
import re
import secrets
import shlex
import shutil
import signal
import socket
import ssl
import subprocess
import sys
import tarfile
import tempfile
import time

# Official release metadata at https://github.com/n0-computer/iroh/releases/tag/v1.7.0
VERSION = "1.7.0"
CHECKSUMS = {
    "x86_64": "5bae9cb4a5cc08a727d2dc8cb1572908daf1311db60daff863b60cb021f53704",
    "aarch64": "20ce9b66f2f288e6c7ae7debd3db798c9ae0d3a6d2ed3d16d7ef825377062171",
}
LOCAL = "127.0.0.1"

# This code travels as the SSH command. Credentials only travel over stdin.
# The remote timeout is independent of the SSH connection and the local clock.
REMOTE = r"""
import hashlib
import os
from pathlib import Path
import platform
import select
import signal
import subprocess
import sys
import tempfile
arch, digest, lifetime = sys.argv[1:]
if os.getuid() == 0 or platform.system() != "Linux" or platform.machine() != arch:
    sys.exit(2)
os.umask(0o077)

def stop(*_):
    raise InterruptedError

signal.signal(signal.SIGHUP, stop)
signal.signal(signal.SIGTERM, stop)
signal.signal(signal.SIGALRM, stop)
signal.alarm(90)
with tempfile.TemporaryDirectory(prefix="stoat-relay-", dir="/tmp") as tmp:
    root = Path(tmp)
    for name in ("iroh-relay", "server.pem", "server.key", "relay.toml"):
        length = int(sys.stdin.buffer.readline(12))
        if length <= 0 or length > 32 * 1024 * 1024:
            sys.exit(3)
        data = sys.stdin.buffer.read(length)
        if len(data) != length:
            sys.exit(4)
        if name == "iroh-relay" and hashlib.sha256(data).hexdigest() != digest:
            sys.exit(5)
        if name == "relay.toml":
            data = data.replace(b"@DIR@", tmp.encode())
        (root / name).write_bytes(data)
        del data
    signal.alarm(0)
    (root / "iroh-relay").chmod(0o700)
    env = dict(PATH="/usr/bin:/bin", HOME=tmp, TOKIO_WORKER_THREADS="1")
    proc = subprocess.Popen(
        ["timeout", "-k", "3", lifetime, "./iroh-relay", "--config-path", "relay.toml"],
        env=env, cwd=tmp, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    try:
        verified = False
        while proc.poll() is None:
            if select.select([sys.stdin], [], [], 0.5)[0]:
                if verified or os.read(0, 1) != b"V":
                    break  # Stop request or SSH EOF.
                # Manual TLS loads the leaf once. A verified handshake proves
                # the relay has finished reading its token list and private key.
                for name in ("server.key", "server.pem", "relay.toml"):
                    (root / name).unlink()
                verified = True
    finally:
        if proc.poll() is None:
            proc.terminate()
        proc.wait(timeout=7)
"""


def checked(*args):
    return subprocess.run(args, check=True, capture_output=True, timeout=90).stdout


def binary(args, root):
    name = f"iroh-relay-v{VERSION}-{args.arch}-unknown-linux-musl.tar.gz"
    archive = args.archive or root / name
    if args.archive is None:
        checked("curl", "--proto", "=https", "--proto-redir", "=https",
                "--max-time", "70", "--max-filesize", "12582912", "-fsSL", "-o", archive,
                f"https://github.com/n0-computer/iroh/releases/download/v{VERSION}/{name}")
    if archive.stat().st_size > 12 * 1024 * 1024:
        raise ValueError("Unexpected relay archive size")
    verified = archive.read_bytes()
    if hashlib.sha256(verified).hexdigest() != CHECKSUMS[args.arch]:
        raise ValueError("Relay archive checksum mismatch")
    with tarfile.open(fileobj=io.BytesIO(verified), mode="r:gz") as bundle:
        member = bundle.getmember("./iroh-relay")
        if not member.isfile() or not 0 < member.size < 32 * 1024 * 1024:
            raise ValueError("Unexpected relay executable")
        return bundle.extractfile(member).read()


def certificates(root):
    # A one-use CA signs a dedicated leaf. Clients still verify the IP SAN.
    ca, ca_key = root / "ca.pem", root / "ca.key"
    server, key, csr = root / "server.pem", root / "server.key", root / "server.csr"
    ec = ["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes"]
    checked("openssl", "req", "-new", "-x509", *ec, "-days", "1",
            "-subj", "/CN=Stoat temporary relay CA",
            "-addext", "basicConstraints=critical,CA:true,pathlen:0",
            "-addext", "keyUsage=critical,keyCertSign,cRLSign", "-keyout", ca_key, "-out", ca)
    checked("openssl", "req", "-new", *ec, "-subj", "/CN=localhost",
            "-keyout", key, "-out", csr)
    ext = root / "server.ext"
    ext.write_text(
        "basicConstraints=critical,CA:false\n"
        "keyUsage=critical,digitalSignature\n"
        "extendedKeyUsage=serverAuth\n"
        f"subjectAltName=IP:{LOCAL}\n", encoding="ascii")
    checked("openssl", "x509", "-req", "-in", csr, "-CA", ca, "-CAkey", ca_key,
            "-CAcreateserial", "-out", server, "-days", "1", "-extfile", ext)
    ca_key.unlink()
    der = checked("openssl", "x509", "-in", ca, "-outform", "DER")
    private_key = key.read_bytes()
    key.unlink()
    return ca, base64.b64encode(der).decode("ascii"), server.read_bytes(), private_key


def config(port, tokens):
    return f"""enable_relay = true
enable_quic_addr_discovery = false
enable_metrics = false
http_bind_addr = "{LOCAL}:0"
relay_urls = ["https://{LOCAL}:{port}/"]
min_protocol_version = "iroh-relay-v3"
access.shared_token = {json.dumps(tokens)}
[tls]
https_bind_addr = "{LOCAL}:{port}"
cert_mode = "Manual"
manual_cert_path = "@DIR@/server.pem"
manual_key_path = "@DIR@/server.key"
""".encode("ascii")


def ssh_command(args, executable):
    opts = ["ssh", "-T", "-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=yes",
            "-o", "UpdateHostKeys=no", "-o", "ControlMaster=no", "-o", "ControlPath=none",
            "-o", "ForwardAgent=no", "-o", "ForwardX11=no", "-o", "ForwardX11Trusted=no",
            "-o", "GatewayPorts=no", "-o", "Tunnel=no", "-o", "RemoteCommand=none",
            "-o", "ProxyJump=none", "-o", "ProxyCommand=none",
            "-o", "PermitLocalCommand=no", "-o", "ConnectTimeout=12",
            "-o", "ExitOnForwardFailure=yes", "-o", "ServerAliveInterval=15",
            "-o", "ServerAliveCountMax=3"]
    settings = checked(*opts, "-G", args.host).splitlines()
    if any(line.startswith((b"localforward ", b"remoteforward ", b"dynamicforward ",
                            b"clearallforwardings yes"))
           for line in settings):
        raise ValueError("Choose an SSH alias without preconfigured port forwards")
    argv = ["python3", "-c", REMOTE, args.arch,
            hashlib.sha256(executable).hexdigest(), str(args.minutes * 60)]
    forward = f"{LOCAL}:{args.port}:{LOCAL}:{args.port}"
    return [*opts, "-L", forward, args.host, shlex.join(argv)]


@contextlib.contextmanager
def relay(cmd, payload):
    proc = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL,
                            stderr=subprocess.DEVNULL, start_new_session=True)
    try:
        for item in payload:
            proc.stdin.write(f"{len(item)}\n".encode("ascii"))
            proc.stdin.write(item)
        proc.stdin.flush()
        del item, payload
        yield proc
    finally:
        with contextlib.suppress(BrokenPipeError):
            proc.stdin.close()
        try:
            status = proc.wait(timeout=14)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
            raise RuntimeError("SSH cleanup unconfirmed. Remote timeout remains active.")
        if status != 0:
            raise RuntimeError("SSH session failed. Check host, port, architecture and permissions.")


def verify(proc, ca, port):
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    tls.load_verify_locations(cafile=str(ca))
    deadline = time.monotonic() + 24
    while time.monotonic() < deadline and proc.poll() is None:
        try:
            with socket.create_connection((LOCAL, port), timeout=3) as raw:
                with tls.wrap_socket(raw, server_hostname=LOCAL):
                    return
        except ssl.SSLCertVerificationError:
            raise
        except OSError:
            time.sleep(0.3)
    raise RuntimeError("Relay did not complete the expected TLS handshake")


def serve(args):
    os.umask(0o077)
    with contextlib.ExitStack() as lifetime:
        with tempfile.TemporaryDirectory(prefix="stoat-relay-private-") as tmp:
            root = Path(tmp)
            executable = binary(args, root)
            cmd = ssh_command(args, executable)
            ca, encoded, cert, key = certificates(root)
            tokens = [secrets.token_urlsafe(32) for _ in range(2)]
            service = relay(cmd, [executable, cert, key, config(args.port, tokens)])
            proc = lifetime.enter_context(service)
            del key, executable
            # SSH upload time is independent of the relay lifetime. Start the
            # client timer after upload, slightly ahead of the remote timeout.
            lifetime_seconds = args.minutes * 60 - 2
            expires = int(time.time()) + lifetime_seconds
            deadline = time.monotonic() + lifetime_seconds
            verify(proc, ca, args.port)
            proc.stdin.write(b"V")
            proc.stdin.flush()
        # Each device gets its own private temporary directory so sharing
        # one profile cannot inadvertently include another device's token.
        for name, token in zip(("desktop", "mobile"), tokens):
            directory = lifetime.enter_context(tempfile.TemporaryDirectory(prefix="stoat-profile-"))
            file = Path(directory) / f"{name}.json"
            with file.open("x", encoding="ascii") as out:
                json.dump(dict(url=f"https://{LOCAL}:{args.port}/", token=token,
                               ca_der=encoded, expires_at=expires), out)
            print(file, flush=True)
        print("Expires", time.strftime("%Y-%m-%d %H:%M:%S %Z", time.localtime(expires)),
              "or press Ctrl+C to stop", flush=True)
        while time.monotonic() < deadline and time.time() < expires:
            if proc.poll() is not None:
                raise RuntimeError("SSH relay stopped before expiry")
            time.sleep(0.5)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("host", help="SSH alias for a Linux host with a known key and non-root user")
    parser.add_argument("--minutes", type=int, default=15)
    parser.add_argument("--port", type=int, default=32443)
    parser.add_argument("--arch", choices=list(CHECKSUMS), default="x86_64")
    parser.add_argument("--archive", type=Path, help="Use a local official musl archive")
    args = parser.parse_args()
    if not re.fullmatch(r"[A-Za-z0-9_][A-Za-z0-9._-]{0,252}", args.host):
        parser.error("Use an SSH host alias")
    if not 1 <= args.minutes <= 60 or not 1024 <= args.port <= 65535:
        parser.error("Use 1–60 minutes and a port between 1024 and 65535")
    if os.name != "posix" or not all(shutil.which(c) for c in ("openssl", "ssh")):
        parser.error("Use a Unix host with OpenSSL and SSH")
    if args.archive is None and not shutil.which("curl"):
        parser.error("Install curl or pass --archive")

    def stop(*_):
        raise KeyboardInterrupt

    signal.signal(signal.SIGTERM, stop)
    signal.signal(signal.SIGHUP, stop)
    try:
        serve(args)
    except KeyboardInterrupt:
        print("Stopped")
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as exc:
        # A subprocess error can include the SSH command. Never print its inputs.
        message = str(exc) if isinstance(exc, (ValueError, RuntimeError)) else type(exc).__name__
        sys.exit(f"Relay error: {message}")


if __name__ == "__main__":
    main()
