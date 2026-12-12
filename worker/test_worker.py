import asyncio
from datetime import datetime, timezone
from pathlib import Path
import sqlite3
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import AsyncMock, Mock, patch
import os

import telegram_worker as worker


class WorkerTests(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.directory = TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        patcher = patch.dict(os.environ, TG_WORKER_DATA=self.directory.name)
        patcher.start()
        self.addCleanup(patcher.stop)
        self.service = worker.Service()

    async def test_qr_wait_transitions_to_ready(self):
        token = Mock(url="tg://login?token=TEST", expires=datetime.now(timezone.utc))
        allow = asyncio.Event()
        token.wait = AsyncMock(side_effect=allow.wait)
        client = Mock(qr_login=AsyncMock(return_value=token))
        with patch.object(self.service, "account", AsyncMock(side_effect=[
            {"state": "login_required"}, {"state": "ready", "id": 10},
        ])):
            self.assertEqual((await self.service.qr_status(client, True))["state"], "qr")
            allow.set()
            await self.service.qr_task
            self.assertEqual((await self.service.qr_status(client, False))["state"], "ready")

    async def test_expired_qr_is_replaced(self):
        first = Mock(url="tg://login?token=expired", expires=datetime.now(timezone.utc))
        second = Mock(url="tg://login?token=fresh", expires=datetime.now(timezone.utc))
        first.wait = AsyncMock(side_effect=asyncio.TimeoutError)
        never = asyncio.Event()
        second.wait = AsyncMock(side_effect=never.wait)
        client = Mock(qr_login=AsyncMock(side_effect=[first, second]))
        with patch.object(self.service, "account", AsyncMock(return_value={"state": "login_required"})):
            self.assertEqual((await self.service.qr_status(client, True))["url"], first.url)
            await asyncio.wait({self.service.qr_task})
            self.assertEqual((await self.service.qr_status(client, False))["url"], second.url)
            self.service.qr_task.cancel()
            await asyncio.gather(self.service.qr_task, return_exceptions=True)

    async def test_qr_password_challenge(self):
        from telethon.errors import SessionPasswordNeededError
        token = Mock(url="tg://login?token=2FA", expires=datetime.now(timezone.utc))
        token.wait = AsyncMock(side_effect=SessionPasswordNeededError(None))
        client = Mock(qr_login=AsyncMock(return_value=token))
        with patch.object(self.service, "account", AsyncMock(return_value={"state": "login_required"})):
            await self.service.qr_status(client, True)
            await asyncio.wait({self.service.qr_task})
            self.assertEqual((await self.service.qr_status(client, False))["state"], "2fa")

    async def test_membership_verified_invite_skips_join_and_preserves_token_case(self):
        from telethon import types
        chat = types.Chat(id=21, title="Nhóm", photo=types.ChatPhotoEmpty(),
                          participants_count=2, date=datetime.now(timezone.utc), version=1)
        client = AsyncMock(return_value=types.ChatInviteAlready(chat=chat))
        checked = await self.service.membership(client, "https://t.me/+CaseAa", -21, True)
        self.assertEqual(checked["state"], "joined")
        self.assertEqual(client.await_count, 1)
        self.assertEqual(client.await_args.args[0].hash, "CaseAa")
        with self.assertRaises(PermissionError):
            await self.service.membership(client, "https://t.me/+CaseAa", -999, True)
        self.assertEqual(client.await_count, 2)

    async def test_membership_public_user_is_never_joined(self):
        from telethon import types
        client = AsyncMock()
        client.get_entity = AsyncMock(return_value=types.User(id=8, bot=True))
        with self.assertRaises(worker.WorkerError) as caught:
            await self.service.membership(client, "https://t.me/fixture_bot", None, True)
        self.assertEqual(caught.exception.code, "not_group")
        client.assert_not_awaited()

    async def test_report_requires_expected_identity(self):
        client = Mock(get_me=AsyncMock(return_value=Mock(id=7)))
        with patch.object(self.service, "client", AsyncMock(return_value=client)):
            with self.assertRaises(PermissionError):
                await self.service.dispatch({"op": "report_send", "account": 10})

    async def test_report_album_is_silent_and_returns_all_ids(self):
        from telethon import types
        chat = types.Chat(id=21, title="Nhóm", photo=types.ChatPhotoEmpty(), participants_count=2,
                          date=datetime.now(timezone.utc), version=1)
        client = Mock(get_me=AsyncMock(return_value=Mock(id=7)),
                      send_file=AsyncMock(return_value=[Mock(id=12), Mock(id=13)]))
        with patch.object(self.service, "client", AsyncMock(return_value=client)), \
                patch.object(self.service, "target", AsyncMock(return_value=chat)):
            result = await self.service.dispatch({"op": "report_send", "account": 7, "peer": -21,
                                                  "media": ["a.png", "b.png"], "html": ["a", "b"], "document": True})
        self.assertEqual(result["messages"], [12, 13])
        self.assertTrue(client.send_file.call_args.kwargs["silent"])
        self.assertTrue(client.send_file.call_args.kwargs["force_document"])
        self.assertEqual(client.send_file.call_args.kwargs["caption"], ["a", "b"])

    async def test_publication_check_requires_matching_sender_and_text(self):
        from telethon import types
        chat = types.Chat(id=21, title="Nhóm", photo=types.ChatPhotoEmpty(),
                          participants_count=2, date=datetime.now(timezone.utc), version=1)
        message = Mock(id=42, out=True, sender_id=7, date=datetime.now(timezone.utc),
                       raw_text="Xác nhận 🟢", entities=[])
        client = Mock(get_me=AsyncMock(return_value=Mock(id=7)),
                      get_entity=AsyncMock(return_value=chat),
                      get_messages=AsyncMock(return_value=message))
        request = {"op": "publication_check", "account": 7, "peer": -21, "message": 42,
                   "html": "Xác nhận 🟢", "earliest": 0}
        with patch.object(self.service, "client", AsyncMock(return_value=client)):
            self.assertEqual((await self.service.dispatch(request))["message"], 42)
            result = await self.service.dispatch({**request, "html": "Nội dung khác"})
            self.assertEqual(result, {})
            message.sender_id = 8
            self.assertEqual(await self.service.dispatch(request), {})

    def test_windows_sqlite_uri_preserves_segments(self):
        from urllib.parse import unquote
        standard = r"C:\Kiểm tra\Phiên 100% # 7.session"
        uri = worker.readonly_session_uri(standard, windows=True)
        self.assertEqual(uri, worker.readonly_session_uri("\\\\?\\" + standard, windows=True))
        self.assertTrue(uri.startswith("file:///C:/"))
        self.assertTrue(uri.endswith("?mode=ro"))
        self.assertIn("Phiên 100% # 7.session", unquote(uri))
        self.assertIn("%3F", worker.readonly_session_uri("C:/path?name.session", windows=True))
        for path in (r"\\server\share\example.session", r"\\?\UNC\server\share\example.session", r"\\.\C:\foo"):
            with self.assertRaisesRegex(worker.WorkerError, "^session_path_namespace$"):
                worker.readonly_session_uri(path, windows=True)
        with self.assertRaisesRegex(worker.WorkerError, "^session_path_long$"):
            worker.readonly_session_uri("C:/" + "a" * 265, windows=True)

    def test_missing_source_never_creates_sqlite(self):
        source = Path(self.directory.name) / "missing #.session"
        copy = source.with_name("copy.session")
        with self.assertRaisesRegex(worker.WorkerError, "^session_missing$"):
            worker.clone_session(source, copy)
        self.assertFalse(source.exists())
        self.assertFalse(copy.exists())

    def test_sqlite_clone_does_not_modify_original(self):
        from telethon.sessions import SQLiteSession
        from contextlib import closing
        for version in (7, 8):
            with self.subTest(version=version):
                source = Path(self.directory.name) / f"source-{version}.session"
                destination = Path(self.directory.name) / f"saved-{version}.session"
                with closing(sqlite3.connect(source)) as conn:
                    conn.executescript(f"""
                        CREATE TABLE version (version integer primary key);
                        INSERT INTO version VALUES ({version});
                        CREATE TABLE sessions (dc_id integer primary key, server_address text,
                            port integer, auth_key blob, takeout_id integer);
                        CREATE TABLE entities (id integer);
                        CREATE TABLE sent_files (id integer);
                        CREATE TABLE update_state (id integer);
                        INSERT INTO sessions VALUES (2,'127.0.0.1',443,randomblob(256),NULL);
                    """)
                    if version == 8:
                        conn.execute("ALTER TABLE sessions ADD COLUMN tmp_auth_key blob")
                    key = conn.execute("SELECT auth_key FROM sessions").fetchone()[0]
                    conn.commit()
                before = source.read_bytes()
                from concurrent.futures import ThreadPoolExecutor
                with ThreadPoolExecutor(max_workers=4) as pool:
                    list(pool.map(lambda _: worker.clone_session(source, destination), range(4)))
                original_copy = destination.read_bytes()
                worker.clone_session(source, destination)
                self.assertEqual(original_copy, destination.read_bytes())
                self.assertEqual(list(destination.parent.glob(".publisher-*.tmp")), [])
                with closing(SQLiteSession(str(destination))) as session:
                    self.assertEqual(session.auth_key.key, key)
                self.assertEqual(before, source.read_bytes())
                self.assertEqual(worker.dependencies()["session_schema"], 8)

    def test_credentials_are_validated(self):
        with patch.dict(os.environ, TG_API_ID="0", TG_API_HASH=""):
            with self.assertRaisesRegex(worker.WorkerError, "^api_id$"):
                worker.credentials()
        with patch.dict(os.environ, TG_API_ID="123", TG_API_HASH="bad"):
            with self.assertRaisesRegex(worker.WorkerError, "^api_hash$"):
                worker.credentials()
