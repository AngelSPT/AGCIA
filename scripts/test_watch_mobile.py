"""Pruebas de seguimiento con árboles efímeros, sin Android ni cola real."""

import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import Mock
import uuid

if __package__:
    from . import watch_mobile as watch
else:
    import watch_mobile as watch


class WatchMobileTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.mobile = self.root / "mobile"
        self.state = self.root / "private/state.json"
        self.contract = self.write("docs/contract/contract.json", "v1")
        self.thread = str(uuid.uuid4())
        self.queue = Mock()
        self.queue.return_value.returncode = 0

    def write(self, relative, data="contenido"):
        path = self.mobile / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(data, encoding="utf-8")
        return path

    def sample(self, now, notify=True):
        return watch.observe(self.mobile, self.state, self.thread if notify else None,
                             now=now, queue=self.queue)

    def test_only_stable_change_queues_fixed_private_message_once(self):
        self.assertEqual(self.sample(0), "baseline")
        self.contract.touch()
        self.assertEqual(self.sample(300), "watching")
        self.contract.write_text("en curso")
        self.assertEqual(self.sample(600), "watching")
        self.contract.write_text("dato simulado privado")
        self.assertEqual(self.sample(900), "watching")
        self.queue.assert_not_called()
        self.assertEqual(self.sample(1200), "notified")
        self.assertEqual(self.sample(3600), "watching")
        self.queue.assert_called_once()
        self.assertEqual(self.queue.call_args.args[0], [
            str(Path.home() / ".local/bin/codex"), "queue", "--thread", self.thread,
            "--resume", "--message", watch.MESSAGE,
        ])
        state = self.state.read_text()
        self.assertEqual(set(json.loads(state)), {"baseline", "last_notice"})
        self.assertEqual(self.state.stat().st_mode & 0o777, 0o600)
        for private in ("dato simulado privado", str(self.mobile), self.thread):
            self.assertNotIn(private, state + watch.MESSAGE)

    def test_rollback_and_no_thread(self):
        self.sample(0)
        self.contract.write_text("v2")
        self.sample(300)
        self.contract.write_text("v1")
        self.sample(600)
        self.contract.write_text("v2")
        self.assertEqual(self.sample(900), "watching")
        self.assertEqual(self.sample(1200, notify=False), "stable-change")
        self.queue.assert_not_called()
        self.assertEqual(self.sample(1500), "notified")

    def test_cooldown_coalesces_changes_and_retries_failed_queue(self):
        self.sample(0)
        self.contract.write_text("v2")
        self.sample(300)
        self.assertEqual(self.sample(600), "notified")
        self.contract.write_text("v3")
        self.sample(900)
        self.assertEqual(self.sample(1200), "stable-change")
        self.contract.write_text("v4")
        self.sample(1500)
        self.assertEqual(self.sample(2100), "stable-change")
        self.queue.assert_called_once()
        self.queue.side_effect = [subprocess.TimeoutExpired("cola", 20),
                                  Mock(returncode=1), Mock(returncode=0)]
        self.assertEqual(self.sample(2400), "queue-failed")
        self.assertEqual(self.sample(2700), "queue-failed")
        self.assertEqual(self.sample(3000), "notified")
        self.assertEqual(self.sample(3300), "watching")
        self.assertEqual(self.queue.call_count, 4)

    def test_technical_changes_and_removals(self):
        baseline = watch.scan(self.mobile)
        for name in (
            "docs/contract/README.md", "docs/contract/examples/valid.json",
            "docs/contract/tests/test_contract.py",
            "app/src/real/java/dev/agcia/remote/ClosedActions.kt",
            "app/src/testReal/java/dev/agcia/remote/data/ClosedRepositoryTest.kt",
            "app/src/androidTestReal/java/dev/agcia/remote/ConnectionTest.kt",
            "app/src/main/java/dev/agcia/remote/data/RemoteRepository.kt",
            "app/src/main/java/dev/agcia/remote/domain/RemoteModels.kt",
            "app/src/main/kotlin/dev/agcia/remote/transport/Codec.kt",
            "app/src/test/java/dev/agcia/remote/domain/EventSyncEngineTest.kt",
            "app/src/main/AndroidManifest.xml",
        ):
            with self.subTest(name=name):
                path = self.write(name)
                self.assertNotEqual(watch.scan(self.mobile), baseline)
                path.unlink()
                self.assertEqual(watch.scan(self.mobile), baseline)

    def test_reciprocal_tracking_does_not_trigger_a_loop(self):
        doc = self.write("docs/integracion-desktop.md", "# API\n\n## Alta\nA")
        baseline = watch.scan(self.mobile)
        doc.write_text("# API\n\n## Seguimiento local de la integración\nCambio\n"
                       "### Temporizador\nCambio\n\n## Alta\nA")
        for name in (
            "scripts/watch_desktop.py", "PROJECT-STATE.md", "docs/qa.md",
            "app/src/demo/java/Client.kt", "app/src/testDemo/java/TransportTest.kt",
            "app/src/main/java/dev/agcia/remote/ui/ReviewScreens.kt",
            "docs/contract/.local/env.json", "app/src/real/secret.properties",
            "app/src/real/build/Generated.kt", "docs/contract/key.pem",
        ):
            self.write(name)
        self.assertEqual(watch.scan(self.mobile), baseline)
        doc.write_text("# API\n\n## Alta\nB")
        self.assertNotEqual(watch.scan(self.mobile), baseline)

    def test_links_special_files_and_oversize_ignored(self):
        baseline = watch.scan(self.mobile)
        outside = self.root / "outside"
        outside.mkdir()
        secret = outside / "file.json"
        secret.write_text("externo")
        (self.contract.parent / "dir").symlink_to(outside)
        (self.contract.parent / "link.json").symlink_to(secret)
        (self.contract.parent / "hard.json").hardlink_to(secret)
        os.mkfifo(self.contract.parent / "pipe.json")
        self.write("docs/contract/large.json", "a" * (watch.MAX_FILE + 1))
        self.assertEqual(watch.scan(self.mobile), baseline)

    def test_unsafe_paths_and_missing_tree_leave_state_untouched(self):
        self.sample(0)
        before = self.state.read_bytes()
        alias = self.root / "alias"
        alias.symlink_to(self.mobile)
        for mobile, state in ((alias, self.state), (self.mobile, self.contract),
                              (self.root / "missing", self.state)):
            with self.assertRaises((OSError, ValueError)):
                watch.observe(mobile, state, self.thread, queue=self.queue)
        self.assertEqual(self.state.read_bytes(), before)
        self.assertEqual(self.contract.read_text(), "v1")
        self.queue.assert_not_called()


if __name__ == "__main__":
    unittest.main()
