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

    def test_sqlite_clone_does_not_modify_original(self):
        source = Path(self.directory.name) / "source.session"
        destination = Path(self.directory.name) / "saved.session"
        conn = sqlite3.connect(source)
        conn.executescript("""
            CREATE TABLE version (v);
            CREATE TABLE sessions (auth_key);
            CREATE TABLE entities (id);
            CREATE TABLE sent_files (id);
            CREATE TABLE update_state (id);
            INSERT INTO sessions VALUES (zeroblob(256));
        """)
        conn.close()
        before = source.read_bytes()
        worker.clone_session(source, destination)
        self.assertTrue(destination.exists())
        self.assertEqual(before, source.read_bytes())
