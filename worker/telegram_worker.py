"""JSON Lines bridge. Telegram exceptions are converted to stable codes."""
import asyncio
from datetime import datetime
from contextlib import closing
import hashlib
import json
import logging
import os
import re
from pathlib import Path, PureWindowsPath, PurePosixPath
import sqlite3
import sys
import tempfile
import traceback

LOGGER = logging.getLogger("bg_pr3a.worker")
handler = logging.StreamHandler(sys.stderr)
handler.setFormatter(logging.Formatter("%(message)s"))
LOGGER.addHandler(handler)
LOGGER.setLevel(logging.WARNING)
LOGGER.propagate = False
TELETHON_VERSION = "1.45.0"


class WorkerError(Exception):
    def __init__(self, code):
        self.code = code
        super().__init__(code)


def credentials():
    api_id = os.environ.get("TG_API_ID", "")
    api_hash = os.environ.get("TG_API_HASH", "")
    if not re.fullmatch(r"[0-9]{1,10}", api_id) or not 0 < int(api_id) < 2**31:
        raise WorkerError("api_id")
    if not re.fullmatch(r"[0-9a-fA-F]{32}", api_hash):
        raise WorkerError("api_hash")
    return int(api_id), api_hash


def dependencies():
    import telethon
    from telethon.sessions.sqlite import CURRENT_VERSION
    if telethon.__version__ != TELETHON_VERSION:
        raise WorkerError("telethon_version")
    if VENDOR.is_dir() and not Path(telethon.__file__).resolve().is_relative_to(VENDOR.resolve()):
        raise WorkerError("vendor")
    return {"version": telethon.__version__, "python": sys.version.split()[0], **{"session_schema": CURRENT_VERSION, "sqlite": sqlite3.sqlite_version, "vendor": VENDOR.is_dir()}}

VENDOR = Path(__file__).resolve().parent / "vendor"
if VENDOR.is_dir():
    sys.path.insert(0, str(VENDOR))


def latest_release():
    from urllib.error import HTTPError
    from urllib.request import Request, urlopen

    request = Request("https://api.github.com/repos/binhcazv4/tele-rs/releases/latest",
                      headers={"Accept": "application/vnd.github+json", "User-Agent": "BG_PR3A"})
    try:
        with urlopen(request, timeout=12) as response:
            result = json.loads(response.read(1024 * 1024))
    except HTTPError as error:
        if error.code == 404:
            return {"version": ""}
        raise WorkerError("update_unavailable") from error
    tag = result.get("tag_name")
    if not isinstance(tag, str) or not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", tag):
        raise WorkerError("update_unavailable")
    return {"version":tag}


def readonly_session_uri(source, windows=None):
    """Build a local SQLite URI without interpreting a Windows device path as an authority."""
    windows = os.name == "nt" if windows is None else windows
    raw = os.fspath(source)
    if windows:
        raw = raw.replace("/", "\\")
        if raw.startswith("\\\\?\\"):
            candidate = raw[4:]
            if not re.match(r"^[a-zA-Z]:\\", candidate):
                raise WorkerError("session_path_namespace")
            raw = candidate
        if raw.startswith("\\\\") or not re.match(r"^[a-zA-Z]:\\", raw):
            raise WorkerError("session_path_namespace")
        # SQLite's Windows build need not use the extended-length filesystem API.
        if len(raw.encode("utf-16-le")) // 2 >= 260:
            raise WorkerError("session_path_long")
        parts = PureWindowsPath(raw).parts[1:]
        if any(part in (".", "..") or part.endswith((" ", ".")) for part in parts):
            raise WorkerError("session_path_namespace")
        path = PureWindowsPath(raw)
    else:
        path = PurePosixPath(raw)
        if not path.is_absolute():
            path = PurePosixPath(os.path.abspath(raw))
    return path.as_uri() + "?mode=ro"


def clone_session(source, dest):
    if dest.exists():
        return
    stage = "source_uri"
    temporary = None
    try:
        uri = readonly_session_uri(source)
        stage = "source_exists"
        if not Path(source).is_file():
            raise WorkerError("session_missing")
        stage = "open_source_ro"
        with closing(sqlite3.connect(uri, uri=True)) as src:
            stage = "validate_schema"
            required = {"version", "sessions", "entities", "sent_files", "update_state"}
            tables = {row[0] for row in src.execute("SELECT name FROM sqlite_master WHERE type='table'")}
            if not required <= tables:
                raise WorkerError("session_invalid")
            row = src.execute("SELECT version FROM version").fetchone()
            if row is None or row[0] not in (7, 8):
                raise WorkerError("session_schema")
            columns = {row[1] for row in src.execute("PRAGMA table_info(sessions)")}
            required = {"dc_id", "server_address", "port", "auth_key", "takeout_id"}
            if row[0] == 8:
                required.add("tmp_auth_key")
            if not required <= columns:
                raise WorkerError("session_invalid")
            if src.execute("SELECT count(*) FROM sessions WHERE length(auth_key)=256").fetchone()[0] != 1:
                raise WorkerError("session_unauthorized")
            stage = "backup_temp"
            with tempfile.NamedTemporaryFile(prefix=".publisher-", suffix=".tmp", dir=dest.parent, delete=False) as tmp:
                temporary = Path(tmp.name)
            with closing(sqlite3.connect(temporary)) as target:
                src.backup(target)
        stage = "publish_copy"
        try:
            # Link publishes the finished file atomically and cannot replace an existing session.
            if os.name == "nt":
                temporary.rename(dest)
            else:
                os.link(temporary, dest)
        except FileExistsError:
            pass
    except (OSError, sqlite3.Error, WorkerError) as error:
        frames = ",".join(f"{frame.name}:{frame.lineno}" for frame in traceback.extract_tb(error.__traceback__))
        LOGGER.warning("BGPR3A_DIAG session_stage_%s type_%s frames_%s", stage, type(error).__name__, frames.replace(":", "_").replace(",", "_"))
        if isinstance(error, WorkerError):
            raise
        raise WorkerError("session_copy_" + stage) from None
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


class Service:
    def __init__(self):
        self.clients = {}
        self.qr = None
        self.qr_task = None
        root = os.environ.get("TG_WORKER_DATA", "")
        if not root or not Path(root).is_absolute():
            raise WorkerError("worker_data_path")
        self.root = Path(root)
        if not self.root.is_dir():
            raise WorkerError("worker_data_path")
        self.session_dir = self.root / "sessions"
        self.session_dir.mkdir(mode=0o700, exist_ok=True)

    async def client(self, source=None, report=False):
        dependencies()
        api_id, api_hash = credentials()
        from telethon import TelegramClient
        if report:
            name = "report"
        else:
            name = "publisher-" + hashlib.sha256(os.fsencode(source)).hexdigest()
        file = self.session_dir / (name + ".session")
        if name not in self.clients:
            if source:
                clone_session(source, file)
            client = TelegramClient(str(file), api_id, api_hash,
                                    timeout=12, connection_retries=1, request_retries=0,
                                    auto_reconnect=False, flood_sleep_threshold=0)
            self.clients[name] = client
        client = self.clients[name]
        if not client.is_connected():
            await client.connect()
        return client

    async def account(self, client, report=False):
        me = await client.get_me()
        if me is None:
            return {"state": "login_required"}
        (self.root / "cache" / "avatars").mkdir(parents=True, exist_ok=True)
        avatar = self.root / "cache" / "avatars" / (("report-" if report else "account-") + str(me.id) + ".jpg")
        if not avatar.exists() and me.photo:
            try:
                await client.download_profile_photo(me, file=str(avatar))
            except Exception:
                pass
        return {"state": "ready", "id": me.id, "title": " ".join(filter(None, [me.first_name, me.last_name])),
                "username": me.username or "", "avatar": str(avatar) if avatar.is_file() else ""}

    async def describe_group(self, client, entity, membership):
        from telethon import utils
        peer = utils.get_peer_id(entity)
        avatar = self.root / "cache" / "avatars" / ("group-" + str(peer) + ".jpg")
        avatar.parent.mkdir(parents=True, exist_ok=True)
        if not avatar.exists() and getattr(entity, "photo", None):
            try:
                await client.download_profile_photo(entity, file=str(avatar))
            except Exception:
                pass
        return {"peer": peer, "title": entity.title, "membership": membership,
                "avatar": str(avatar) if avatar.is_file() else ""}

    async def group(self, client, link, join=False):
        from telethon import functions, types
        tail = link.removeprefix("https://t.me/")
        if tail.startswith("+"):
            invite = tail[1:]
            response = await client(functions.messages.CheckChatInviteRequest(invite))
            if isinstance(response, types.ChatInviteAlready):
                entity = response.chat
            elif join:
                updates = await client(functions.messages.ImportChatInviteRequest(invite))
                entity = updates.chats[0]
            else:
                return {"peer": None, "title": getattr(response, "title", ""), "membership": "not_member"}
        else:
            entity = await client.get_entity(tail)
            if not isinstance(entity, (types.Channel, types.Chat)) or getattr(entity, "broadcast", False):
                raise ValueError()
            if getattr(entity, "left", False) and join:
                await client(functions.channels.JoinChannelRequest(entity))
                entity = await client.get_entity(tail)
        if not isinstance(entity, (types.Channel, types.Chat)) or getattr(entity, "broadcast", False):
            raise ValueError()
        return await self.describe_group(client, entity, "not_member" if getattr(entity, "left", False) else "member")

    async def membership(self, client, link, expected, join):
        from telethon import errors, functions, types, utils
        tail = link.removeprefix("https://t.me/")
        invite = tail.startswith("+")
        if invite:
            token = tail[1:]
            try:
                response = await client(functions.messages.CheckChatInviteRequest(token))
            except (errors.InviteHashExpiredError, errors.InviteHashInvalidError) as exc:
                raise WorkerError("bad_link") from exc
            if isinstance(response, types.ChatInviteAlready):
                entity = response.chat
                joined = True
            elif isinstance(response, types.ChatInvitePeek):
                entity = response.chat
                joined = False
            else:
                if getattr(response, "broadcast", False):
                    raise WorkerError("not_group")
                if not join:
                    return {"peer": None, "state": "unresolved"}
                # An invite without a visible identity can only be authorized
                # as the exact token. Never mutate an already-bound peer here.
                if expected is not None:
                    raise PermissionError()
                updates = await client(functions.messages.ImportChatInviteRequest(token))
                chats = [chat for chat in updates.chats if isinstance(chat, (types.Channel, types.Chat))]
                if len(chats) != 1 or getattr(chats[0], "broadcast", False):
                    raise WorkerError("worker_error")
                return {"peer": utils.get_peer_id(chats[0]), "title": chats[0].title, "state": "joined"}
        else:
            try:
                try:
                    entity = await client.get_entity(tail)
                except ValueError:
                    # Telethon can wrap UsernameNotOccupiedError as ValueError.
                    # Only a definitive RPC error may disable a destination.
                    await client(functions.contacts.ResolveUsernameRequest(tail))
                    raise WorkerError("worker_error")
            except (errors.UsernameInvalidError, errors.UsernameNotOccupiedError) as exc:
                raise WorkerError("bad_link") from exc
            joined = False
        if not isinstance(entity, (types.Channel, types.Chat)) or getattr(entity, "broadcast", False):
            raise WorkerError("not_group")
        peer = utils.get_peer_id(entity)
        if expected is not None and peer != expected:
            raise PermissionError()
        if not invite:
            if isinstance(entity, types.Channel):
                try:
                    participant = await client(functions.channels.GetParticipantRequest(entity, "me"))
                    entry = participant.participant
                    joined = not isinstance(entry, types.ChannelParticipantLeft) and not getattr(entry, "left", False)
                except errors.UserNotParticipantError:
                    joined = False
            else:
                full = await client(functions.messages.GetFullChatRequest(entity.id))
                participants = getattr(full.full_chat.participants, "participants", None)
                if participants is None:
                    raise PermissionError()
                me = await client.get_me()
                joined = any(participant.user_id == me.id for participant in participants)
        if not joined and join:
            if invite:
                await client(functions.messages.ImportChatInviteRequest(token))
            elif isinstance(entity, types.Channel):
                await client(functions.channels.JoinChannelRequest(entity))
            else:
                raise PermissionError()
            return await self.membership(client, link, peer, False)
        return {"peer": peer, "title": entity.title, "state": "joined" if joined else "not_joined"}

    async def target(self, client, peer, media=False, document=False, link=None):
        from telethon import errors, functions, types, utils
        try:
            entity = await client.get_entity(peer)
        except ValueError:
            if not link:
                raise
            tail = link.removeprefix("https://t.me/")
            if tail.startswith("+"):
                invite = await client(functions.messages.CheckChatInviteRequest(tail[1:]))
                if not isinstance(invite, types.ChatInviteAlready):
                    raise WorkerError("not_member")
                entity = invite.chat
            else:
                entity = await client.get_entity(tail)
        if (not isinstance(entity, (types.Channel, types.Chat)) or getattr(entity, "broadcast", False)
                or utils.get_peer_id(entity) != peer):
            raise ValueError()
        if getattr(entity, "left", False):
            raise WorkerError("not_member")
        try:
            permissions = await client.get_permissions(entity, "me")
        except errors.UserNotParticipantError:
            raise WorkerError("not_member") from None
        if permissions.is_creator or permissions.is_admin:
            return entity
        rights = [getattr(entity, "default_banned_rights", None), getattr(permissions.participant, "banned_rights", None)]
        fields = ("send_messages", "send_media", "send_docs" if document else "send_photos") if media else ("send_messages", "send_plain")
        if any(getattr(right, flag, False) for right in rights for flag in fields):
            raise PermissionError()
        return entity

    async def qr_status(self, client, begin):
        from telethon.errors import SessionPasswordNeededError
        if self.qr_task and self.qr_task.done():
            task, self.qr_task = self.qr_task, None
            try:
                task.result()
            except asyncio.TimeoutError:
                self.qr = None
                begin = True
            except SessionPasswordNeededError:
                self.qr = "2fa"
            else:
                self.qr = None
        if self.qr == "2fa":
            return {"state": "2fa"}
        result = await self.account(client, True)
        if result["state"] == "ready":
            return result
        if begin and self.qr_task is None:
            self.qr = await client.qr_login()
            self.qr_task = asyncio.create_task(self.qr.wait())
        if self.qr_task is not None:
            return {"state": "qr", "url": self.qr.url, "expires": self.qr.expires.isoformat()}
        return result

    async def dispatch(self, req):
        op = req["op"]
        if op == "ping":
            result = dependencies()
            result["membership_protocol"] = 1
            if os.name == "nt":
                import ctypes
                result["console"] = bool(ctypes.windll.kernel32.GetConsoleWindow())
            return result
        if op == "session_probe":
            with tempfile.TemporaryDirectory(prefix=".probe-", dir=self.session_dir) as directory:
                copy = Path(directory) / "probe.session"
                clone_session(req["source"], copy)
                dependencies()
                from telethon.sessions import SQLiteSession
                with closing(SQLiteSession(str(copy))) as session:
                    return {"valid": bool(session.auth_key)}
        if op == "latest_release":
            return await asyncio.to_thread(latest_release)
        from telethon import utils
        report = op.startswith("report_")
        client = await self.client(req.get("source"), report)
        if op in ("report_login", "report_status"):
            return await self.qr_status(client, op == "report_login")
        if op == "report_password":
            await client.sign_in(password=req["password"])
            self.qr = None
            return await self.account(client, True)
        if op == "report_logout":
            if self.qr_task:
                self.qr_task.cancel()
                await asyncio.gather(self.qr_task, return_exceptions=True)
            self.qr = self.qr_task = None
            if await client.is_user_authorized():
                if not await client.log_out():
                    raise PermissionError()
            else:
                await client.disconnect()
                (self.session_dir / "report.session").unlink(missing_ok=True)
            self.clients.pop("report", None)
            return {"state": "login_required"}
        if op == "account":
            return await self.account(client)
        me = await client.get_me()
        if me is None or me.id != req["account"]:
            raise PermissionError()
        if op in ("membership_check", "membership_join"):
            return await self.membership(client, req["link"], req.get("peer"), op == "membership_join")
        if op in ("group", "report_group"):
            group = await self.group(client, req["link"], req.get("join", False) and not report)
            if report:
                await self.target(client, group["peer"], media=True, document=req.get("document", False))
            return group
        if op == "publication_check":
            from telethon.extensions import html
            entity = await client.get_entity(req["peer"])
            if utils.get_peer_id(entity) != req["peer"]:
                raise PermissionError()
            message = await client.get_messages(entity, ids=req["message"])
            expected, entities = html.parse(req["html"])
            if (not message or not message.out or message.sender_id != me.id or
                    message.date.timestamp() < req["earliest"] or message.raw_text != expected or
                    not all(e in (message.entities or []) for e in entities)):
                return {}
            username = getattr(entity, "username", None)
            link = (f"https://t.me/{username}/{message.id}" if username
                    else f"https://t.me/c/{entity.id}/{message.id}" if req["peer"] < -1000000000000 else "")
            return {"message": message.id, "sent": message.date.isoformat(), "link": link}
        if op == "report_check":
            entity = await client.get_entity(req["peer"])
            async for message in client.iter_messages(entity, from_user="me", search=req["marker"], limit=30):
                if req["marker"] in message.raw_text:
                    if req["count"] == 1:
                        return {"messages": [message.id]}
                    if message.grouped_id:
                        nearby = await client.get_messages(entity, ids=list(range(max(1, message.id - 10), message.id + 11)))
                        matches = [m.id for m in nearby if m and m.grouped_id == message.grouped_id and m.out]
                        if len(matches) == req["count"]:
                            return {"messages": matches}
            return {"messages": []}
        media = req["media"]
        entity = await self.target(client, req["peer"], bool(media), req.get("document", False), req.get("group_link"))
        if utils.get_peer_id(entity) != req["peer"]:
            raise ValueError()
        if media:
            result = await client.send_file(entity, media[0] if len(media) == 1 else media,
                                            caption=req["html"], parse_mode="html",
                                            silent=report, force_document=req.get("document", False))
        else:
            result = await client.send_message(entity, req["html"], parse_mode="html", link_preview=False, silent=report)
        messages = result if isinstance(result, list) else [result]
        if len(messages) != max(1, len(media)):
            raise RuntimeError()
        message = messages[0]
        username = getattr(entity, "username", None)
        link = (f"https://t.me/{username}/{message.id}" if username
                else f"https://t.me/c/{entity.id}/{message.id}" if req["peer"] < -1000000000000 else "")
        header = getattr(message, "reply_to", None)
        topic = (getattr(header, "reply_to_top_id", None) or getattr(header, "reply_to_msg_id", None)
                 if getattr(header, "forum_topic", False) else None)
        sent = getattr(message, "date", None)
        return {"message": message.id, "messages": [m.id for m in messages], "link": link, "topic": topic,
                "sent": sent.isoformat() if isinstance(sent, datetime) else None}


async def main():
    os.umask(0o077)
    service = Service()
    while line := await asyncio.to_thread(sys.stdin.buffer.readline):
        request_id = None
        try:
            req = json.loads(line)
            if req["op"] == "shutdown":
                break
            request_id = req["request_id"]
            result = await asyncio.wait_for(service.dispatch(req), timeout=120)
            response = {"request_id": request_id, "ok": True, "data": result}
        except Exception as exc:
            name = type(exc).__name__
            code = exc.code if isinstance(exc, WorkerError) else {"FloodWaitError": "flood_wait", "SlowModeWaitError": "flood_wait",
                    "InviteRequestSentError": "pending", "InviteHashExpiredError": "inaccessible",
                    "InviteHashInvalidError": "inaccessible", "ChannelPrivateError": "inaccessible",
                    "UsernameNotOccupiedError": "inaccessible", "UsernameInvalidError": "invalid",
                    "ChannelsTooMuchError": "join_limit", "UsersTooMuchError": "inaccessible", "PasswordHashInvalidError": "invalid_password",
                    "ChatWriteForbiddenError": "restricted", "UserBannedInChannelError": "restricted",
                    "PermissionError": "restricted", "ValueError": "invalid", "ModuleNotFoundError": "dependency",
                    "DatabaseError": "session_invalid", "OperationalError": "sqlite",
                    "TimeoutError": "timeout", "ConnectionError": "connection"}.get(name, "worker_error")
            LOGGER.warning("Yêu cầu lỗi (%s)", code)
            response = {"request_id": request_id, "ok": False, "code": code}
            if code == "flood_wait":
                response["seconds"] = int(exc.seconds)
        print(json.dumps(response, ensure_ascii=True), flush=True)
    if service.qr_task:
        service.qr_task.cancel()
        await asyncio.gather(service.qr_task, return_exceptions=True)
    for client in service.clients.values():
        await client.disconnect()


if __name__ == "__main__":
    try:
        asyncio.run(main())
    except Exception:
        LOGGER.error("Worker dừng đột ngột")
        sys.exit(1)
