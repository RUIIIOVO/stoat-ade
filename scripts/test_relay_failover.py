"""Exercise iroh failover using two disposable TLS relays on 127.0.0.1.

Run python3 -B scripts/test_relay_failover.py /path/to/iroh-relay with the official
1.7.0 binary, OpenSSL, and the locked Cargo dependencies cached locally.
"""
import argparse
import asyncio
import contextlib
import json
import secrets
import os
from pathlib import Path
import socket
import subprocess
import tempfile

from relay_ssh import LOCAL, VERSION, certificates, config


def port():
    with socket.socket() as s:
        s.bind((LOCAL, 0))
        return s.getsockname()[1]


async def proxy(reader, writer, upstream):
    async def pump(src, dst, delay=0):
        try:
            while data := await src.read(16384):
                if delay:
                    # Inject downstream latency, without changing system networking.
                    await asyncio.sleep(delay)
                dst.write(data)
                await dst.drain()
        except OSError:
            pass
        finally:
            dst.close()

    try:
        remote, upstream_writer = await asyncio.open_connection(LOCAL, upstream)
        await asyncio.gather(pump(reader, upstream_writer), pump(remote, writer, 0.055))
    finally:
        writer.close()


@contextlib.asynccontextmanager
async def serve(binary, folder, slow=False, tokens=None):
    backend = port()
    endpoint = f"https://{LOCAL}:{backend}/"
    async with contextlib.AsyncExitStack() as stack:
        if slow:
            frontend = await asyncio.start_server(
                lambda r, w: proxy(r, w, backend), LOCAL, 0)
            await stack.enter_async_context(frontend)
            endpoint = f"https://{LOCAL}:{frontend.sockets[0].getsockname()[1]}/"
        settings = config(backend, tokens or []).decode().replace("@DIR@", ".")
        settings = settings.replace(f"https://{LOCAL}:{backend}/", endpoint)
        settings = settings.replace("access.shared_token = []\n", "")
        file = folder / f"{backend}.toml"
        file.write_text(settings)
        relay = await asyncio.create_subprocess_exec(
            binary, "--config-path", file, cwd=folder, stdout=asyncio.subprocess.DEVNULL,
            env={"HOME": str(folder), "PATH": os.defpath, "TOKIO_WORKER_THREADS": "1"})
        try:
            async def ready():
                while relay.returncode is None:
                    try:
                        _, writer = await asyncio.open_connection(LOCAL, backend)
                        writer.close()
                        return
                    except OSError:
                        await asyncio.sleep(0.03)
                raise RuntimeError("Local relay failed to start")

            await asyncio.wait_for(ready(), 5)
            yield endpoint, relay
        finally:
            if relay.returncode is None:
                relay.terminate()
            await relay.wait()


async def check(binary, folder):
    _, ca, _, key = certificates(folder)
    (folder / "server.key").write_bytes(key)
    async with serve(binary, folder) as (fast, primary), serve(binary, folder, True) as (slow, _):
        env = dict(os.environ, STOAT_QA_FAST=fast, STOAT_QA_SLOW=slow, STOAT_QA_LAB_CA=ca)
        test = await asyncio.create_subprocess_exec(
            "cargo", "test", "--locked", "--offline", "-p", "stoat-link", "--features",
            "desktop", "switch_on_lost_home_relay", "--", "--ignored", "--nocapture",
            cwd=Path(__file__).resolve().parents[1], env=env,
            stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.STDOUT)
        switched = False
        try:
            async for line in test.stdout:
                if b"lab: cut primary" in line:
                    primary.terminate()
                    await primary.wait()
                    switched = True
                print(line.decode(errors="replace").rstrip(), flush=True)
            if await test.wait() or not switched:
                raise RuntimeError("Relay switchover was not confirmed")
        finally:
            if test.returncode is None:
                test.terminate()
                await test.wait()


async def check_renewal(binary, folder):
    """Reproduce expiry, failed and successful rotation and desktop revocation."""
    _, ca, _, key = certificates(folder)
    (folder / "server.key").write_bytes(key)
    tokens = [secrets.token_urlsafe(32) for _ in range(3)]
    async with serve(binary, folder, tokens=tokens) as (endpoint, _):
        env = dict(os.environ, STOAT_HERDR_BIN="/usr/bin/false", STOAT_LINK_LOOPBACK="1",
                   STOAT_DATA_DIR=str(folder))
        for name, token in zip(("DESKTOP", "MOBILE", "RENEWAL"), tokens):
            path = folder / f"{name}.json"
            path.write_text(json.dumps(dict(url=endpoint, token=token, ca_der=ca)), encoding="ascii")
            env["STOAT_QA_" + name] = str(path)
        check = await asyncio.create_subprocess_exec(
            "cargo", "test", "--locked", "--offline", "-p", "stoat-mobile", "--lib",
            "private_relay_renewal", "--", "--ignored", cwd=Path(__file__).resolve().parents[1], env=env)
        try:
            if await check.wait():
                raise RuntimeError("Private relay renewal failed")
        finally:
            if check.returncode is None:
                check.terminate()
                await check.wait()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--renewal", action="store_true", help="test private relay credential renewal instead")
    args = parser.parse_args()
    binary = args.binary.resolve()
    if subprocess.check_output([binary, "--version"], text=True).strip() != f"iroh-relay {VERSION}":
        parser.error(f"Expected iroh-relay {VERSION}")
    os.umask(0o077)
    with tempfile.TemporaryDirectory(prefix="stoat-relays-") as temp:
        asyncio.run((check_renewal if args.renewal else check)(binary, Path(temp)))
