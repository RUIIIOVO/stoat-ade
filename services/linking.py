"""Short-lived, signed-in device requests. No browser link can issue a session."""
from dataclasses import dataclass
import re
import threading
import time

import identity as auth


@dataclass(repr=False)
class Request:
    challenge: str
    session_hash: str
    provider: str
    user: str
    email: str
    expires: float
    stage: str = "open"
    subject: str = ""
    provider_email: str = ""


# Pending login flows already use a single server process. Restarting it
# cancels pending requests, including browser approvals not yet redeemed.
PENDING: dict[str, Request] = {}
LOCK = threading.Lock()


def _prune():
    now = time.monotonic()
    for key in list(PENDING):
        if PENDING[key].expires <= now:
            del PENDING[key]


def _target(db, session_hash):
    return db.execute("SELECT a.id, a.email FROM accounts a JOIN sessions s ON s.user_id=a.id "
                      "WHERE s.token=? AND s.expires>?", (session_hash, int(time.time()))).fetchone()


def _check(db, link, subject="", provider_email=""):
    if (PENDING.get(link.challenge) is not link or link.expires <= time.monotonic()
            or _target(db, link.session_hash) != (link.user, link.email)):
        raise auth.Denied("绑定已过期或已取消。")
    if not auth.configured(link.provider) or not auth.configured("email"):
        raise auth.Denied("暂时无法添加登录方式。")
    occupied = db.execute("SELECT 1 FROM identities WHERE provider=? AND (user_id=? OR subject=?)",
                          (link.provider, link.user, subject)).fetchone()
    # A different, verified primary email is acceptable. If it already names
    # another Stoat account, linking would change sign-in routing for that user.
    different = provider_email and db.execute("SELECT 1 FROM accounts WHERE email=? AND id<>?",
                                             (provider_email, link.user)).fetchone()
    if occupied or different:
        link.stage = "conflict"
        raise auth.Denied("此登录方式已被使用，账号不会合并。")


def claim(code):
    """A device code is single-use. Neither the URL nor the cookie carries it."""
    if not code.isascii():
        raise auth.Denied("设备码无效或已过期。")
    value = code.strip().replace("-", "").replace(" ", "").upper()
    if not re.fullmatch("[A-HJ-NP-Z2-9]{10}", value):
        raise auth.Denied("设备码无效或已过期。")
    with LOCK:
        _prune()
        link = PENDING.get(auth.digest(value))
        if not link or link.stage != "open":
            raise auth.Denied("设备码无效或已过期。")
        with auth.transaction() as db:
            _check(db, link)
        link.stage = "claimed"
        return link


def check(link, subject="", provider_email="", *, approve=False):
    """Recheck before OAuth, showing a target, mailing and confirming."""
    with LOCK:
        if link.stage != "claimed":
            raise auth.Denied("绑定已过期或已取消。")
        with auth.transaction() as db:
            _check(db, link, subject, provider_email)
        if approve:
            if not subject:
                raise auth.Denied("请重新选择登录方式。")
            link.subject = subject
            link.provider_email = provider_email
            link.expires = min(link.expires, time.monotonic() + auth.GRANT_TTL)
            link.stage = "approved"
            return max(1, int(link.expires - time.monotonic()))


def device(method, token, challenge, provider):
    """Only the same authenticated device can start, redeem or cancel a request."""
    if not token:
        return 401, None
    if not re.fullmatch(r"[a-f0-9]{64}", challenge):
        return 400, None
    session_hash = auth.digest(token)
    with LOCK, auth.transaction() as db:
        _prune()
        owner = _target(db, session_hash)
        if not owner:
            return 401, None
        link = PENDING.get(challenge)
        if method == "PUT":
            if provider not in auth.PROVIDERS:
                return 400, None
            if not auth.configured(provider) or not auth.configured("email"):
                return 503, None
            if link or db.execute("SELECT 1 FROM identities WHERE provider=? AND user_id=?",
                                  (provider, owner[0])).fetchone():
                return 409, None
            # One device can have a single pending link. Replacing it cannot
            # authorize an old browser: _check also verifies object identity.
            for key in list(PENDING):
                if PENDING[key].session_hash == session_hash:
                    del PENDING[key]
            if len(PENDING) >= 512:
                return 429, None
            PENDING[challenge] = Request(challenge, session_hash, provider, *owner,
                                         time.monotonic() + auth.LOGIN_TTL)
            return 201, None
        if not link or link.session_hash != session_hash or owner != (link.user, link.email):
            return 410, None
        if method == "DELETE":
            if link.stage != "linked":
                del PENDING[challenge]
                return 204, None
        elif method != "POST":
            return 405, None
        if link.stage == "conflict":
            return 409, None
        if link.stage not in ("approved", "linked"):
            return 202, None
        if link.stage == "approved":
            # Recheck under the SQLite write lock. Another device may have
            # registered this identity after the browser sent the code.
            try:
                _check(db, link, link.subject, link.provider_email)
            except auth.Denied:
                return 409, None
            db.execute("INSERT INTO identities(provider,subject,user_id) VALUES (?,?,?)",
                       (link.provider, link.subject, link.user))
        # No fresh grant, token or lifetime. Fetch under the same lock.
        result = auth._session(db, token, int(time.time()))
        if not result:
            db.rollback()
            return 401, None
        db.commit()
        link.stage = "linked"
        return 200, result
