"""Lifecycle tests for Track 3 App(root=..., chrome=...), persistent asyncio
event loop in App.serve(), and --gpui-serve reverse-pipe App.run().
"""

from __future__ import annotations

import asyncio
import contextlib
import io
import json
import os
import subprocess
import sys
import tempfile
import textwrap
from pathlib import Path
from threading import Event as ThreadEvent, Thread
import unittest
from unittest.mock import MagicMock, patch

from gpui_toolkit import App, Event, Section, SessionContext, section, ui
from gpui_toolkit.data import Dataset
from gpui_toolkit.miniapp import MiniAppConfig


INITIALIZE = {
    "type": "initialize",
    "session_version": 1,
    "capabilities": ["events", "patches", "effects", "commands", "profiler_telemetry"],
}
SHUTDOWN = {"type": "shutdown", "reason": "test"}


def _wire(*messages: dict) -> bytes:
    return "".join(json.dumps(message) + "\n" for message in messages).encode("utf-8")


class AppDeclarationTests(unittest.TestCase):
    def test_root_builds_single_main_section_and_omits_default_chrome(self):
        node = ui.text("hello", id="greeting")
        app = App(title="Single Page", root=node)
        spec = app.to_spec()

        self.assertEqual(
            spec["sections"],
            [{"id": "main", "label": "Single Page", "content": node.to_spec()}],
        )
        self.assertNotIn("chrome", spec)

    def test_root_uses_miniapp_title_and_serializes_explicit_chrome(self):
        config = MiniAppConfig(title="Mini Title", app_name="mini-app", width=900, height=600)
        for chrome in ("auto", "none", "sidebar"):
            app = App(
                title="Ignored Title",
                root={"kind": "text", "id": "body", "text": "ok"},
                miniapp=config,
                chrome=chrome,
            )
            spec = app.to_spec()
            self.assertEqual(spec["chrome"], chrome)
            self.assertEqual(spec["sections"][0]["id"], "main")
            self.assertEqual(spec["sections"][0]["label"], "Mini Title")

    def test_root_and_sections_validation_edge_cases(self):
        node = {"kind": "text", "id": "n", "text": "hi"}
        with self.assertRaisesRegex(ValueError, "either root or sections"):
            App(title="Both", sections=[section("a", "A", node)], root=node).to_spec()

        with self.assertRaisesRegex(ValueError, "at least one section"):
            App(title="Empty").to_spec()

        with self.assertRaisesRegex(ValueError, "chrome"):
            App(title="Bad Chrome", root=node, chrome="floating").to_spec()  # type: ignore[arg-type]

    def test_positional_constructor_remains_compatible(self):
        app = App("Positional", [Section("s1", "S1", {"kind": "text", "id": "t", "text": "v"})])
        spec = app.to_spec()
        self.assertEqual(spec["title"], "Positional")
        self.assertEqual(len(spec["sections"]), 1)
        self.assertNotIn("chrome", spec)


class PersistentAsyncioServeTests(unittest.TestCase):
    def test_persistent_event_loop_identity_and_background_task_across_events(self):
        class AsyncSessionApp(App):
            def __init__(self) -> None:
                super().__init__(
                    title="Async Loop",
                    root={"kind": "text", "id": "status", "text": "init"},
                    serial_reducer=True,
                )
                self.loops: list[asyncio.AbstractEventLoop] = []
                self.queue: asyncio.Queue[str] | None = None
                self.bg_task: asyncio.Task[None] | None = None
                self.processed: list[str] = []

            async def _worker(self) -> None:
                assert self.queue is not None
                try:
                    while True:
                        item = await self.queue.get()
                        self.processed.append(item)
                        self.queue.task_done()
                except asyncio.CancelledError:
                    self.processed.append("cancelled")
                    raise

            async def on_session_ready(self, context: SessionContext) -> None:
                self.loops.append(asyncio.get_running_loop())
                self.queue = asyncio.Queue()
                self.bg_task = asyncio.create_task(self._worker())

            async def on_action(self, event: Event, context: SessionContext) -> None:
                self.loops.append(asyncio.get_running_loop())
                assert self.queue is not None
                assert self.bg_task is not None and not self.bg_task.done()
                await self.queue.put(f"action:{event.action}")
                context.patch(
                    [{"op": "set", "id": "status", "property": "text", "value": event.action}],
                    request_id=event.id,
                )

            async def on_effect_result(self, request_id: str, result, context: SessionContext) -> None:
                self.loops.append(asyncio.get_running_loop())
                assert self.queue is not None
                await self.queue.put(f"effect:{request_id}")

            async def on_command_result(self, request_id: str, result, context: SessionContext) -> None:
                self.loops.append(asyncio.get_running_loop())
                assert self.queue is not None
                await self.queue.put(f"command:{request_id}")

            async def on_session_shutdown(self, context: SessionContext) -> None:
                self.loops.append(asyncio.get_running_loop())
                assert self.queue is not None
                await self.queue.join()
                if self.bg_task is not None and not self.bg_task.done():
                    self.bg_task.cancel()
                    try:
                        await self.bg_task
                    except asyncio.CancelledError:
                        pass

        app = AsyncSessionApp()
        incoming = io.BytesIO(
            _wire(
                INITIALIZE,
                {
                    "type": "event",
                    "id": "ev-1",
                    "sequence": 1,
                    "node_id": "btn",
                    "event": "click",
                    "action": "step-1",
                    "payload": {},
                },
                {
                    "type": "effect_result",
                    "request_id": "eff-1",
                    "result": {"ok": True},
                },
                {
                    "type": "command_result",
                    "request_id": "cmd-1",
                    "result": {"ok": True},
                },
                {
                    "type": "event",
                    "id": "ev-2",
                    "sequence": 2,
                    "node_id": "btn",
                    "event": "click",
                    "action": "step-2",
                    "payload": {},
                },
                SHUTDOWN,
            )
        )
        outgoing = io.BytesIO()
        app.serve(input_stream=incoming, output_stream=outgoing)

        self.assertEqual(len(app.loops), 6)
        first_loop = app.loops[0]
        self.assertTrue(all(loop is first_loop for loop in app.loops))
        self.assertTrue(first_loop.is_closed())
        self.assertEqual(
            app.processed,
            ["action:step-1", "effect:eff-1", "command:cmd-1", "action:step-2", "cancelled"],
        )
        messages = [json.loads(line) for line in outgoing.getvalue().splitlines()]
        patches = [m for m in messages if m["type"] == "patch"]
        self.assertEqual(len(patches), 2)

    def test_serial_reducer_async_handler_does_not_hold_publication_lock_across_await(self):
        lock_free_during_await = False
        await_started = ThreadEvent()
        probe_done = ThreadEvent()

        class NoDeadlockApp(App):
            async def on_action(self, event: Event, context: SessionContext) -> None:
                nonlocal lock_free_during_await
                context.patch(
                    [{"op": "set", "id": "lbl", "property": "text", "value": "before"}],
                    request_id=event.id,
                )

                def probe_during_sleep() -> None:
                    nonlocal lock_free_during_await
                    if await_started.wait(timeout=5.0):
                        acquired = context._publication_lock.acquire(blocking=False)
                        if acquired:
                            context._publication_lock.release()
                        lock_free_during_await = acquired
                    probe_done.set()

                probe_thread = Thread(target=probe_during_sleep, daemon=True)
                probe_thread.start()
                asyncio.get_running_loop().call_soon(await_started.set)
                await asyncio.sleep(0.03)
                probe_thread.join(timeout=5.0)
                await asyncio.to_thread(
                    lambda: context.send({"type": "heartbeat", "id": "from-worker"})
                )
                context.patch(
                    [{"op": "set", "id": "lbl", "property": "text", "value": "after"}],
                    request_id=event.id,
                )

        app = NoDeadlockApp(
            title="No Deadlock",
            root={"kind": "text", "id": "lbl", "text": "init"},
            serial_reducer=True,
        )
        incoming = io.BytesIO(
            _wire(
                INITIALIZE,
                {
                    "type": "event",
                    "id": "ev-1",
                    "sequence": 1,
                    "node_id": "lbl",
                    "event": "click",
                    "action": "ping",
                    "payload": {},
                },
                SHUTDOWN,
            )
        )
        outgoing = io.BytesIO()
        errors: list[BaseException] = []

        def run_serve() -> None:
            try:
                app.serve(input_stream=incoming, output_stream=outgoing)
            except BaseException as exc:  # pragma: no cover
                errors.append(exc)

        thread = Thread(target=run_serve, daemon=True)
        thread.start()
        thread.join(timeout=5.0)
        self.assertFalse(thread.is_alive(), "App.serve deadlocked on _publication_lock")
        self.assertEqual(errors, [])
        self.assertTrue(probe_done.is_set())
        self.assertTrue(lock_free_during_await)
        messages = [json.loads(line) for line in outgoing.getvalue().splitlines()]
        self.assertEqual(
            [m["type"] for m in messages],
            ["ready", "snapshot", "patch", "heartbeat", "patch"],
        )

    def test_eof_runs_shutdown_and_joins_executor_before_cancelling_loop_tasks(self):
        worker_entered = ThreadEvent()
        release_worker = ThreadEvent()
        bg_cancelled = ThreadEvent()
        events_order: list[str] = []

        class EofOrderApp(App):
            def __init__(self) -> None:
                super().__init__(
                    title="EOF Order",
                    root={"kind": "text", "id": "lbl", "text": "init"},
                    serial_reducer=False,
                )
                self.loop_ref: asyncio.AbstractEventLoop | None = None
                self.bg_task: asyncio.Task[None] | None = None

            async def _background(self) -> None:
                try:
                    await asyncio.Event().wait()
                except asyncio.CancelledError:
                    events_order.append("bg_cancelled")
                    bg_cancelled.set()
                    raise

            async def on_session_ready(self, context: SessionContext) -> None:
                self.loop_ref = asyncio.get_running_loop()
                self.bg_task = asyncio.create_task(self._background())

            def on_action(self, event: Event, context: SessionContext) -> None:
                worker_entered.set()
                release_worker.wait(timeout=5.0)
                assert self.loop_ref is not None
                assert not bg_cancelled.is_set()
                assert not self.loop_ref.is_closed()
                events_order.append("worker_finished")

            async def on_session_shutdown(self, context: SessionContext) -> None:
                assert not bg_cancelled.is_set()
                events_order.append("shutdown_ran")

        app = EofOrderApp()
        read_fd, write_fd = os.pipe()
        incoming = os.fdopen(read_fd, "rb")
        outgoing = io.BytesIO()
        serve_errors: list[BaseException] = []

        def run_serve() -> None:
            try:
                app.serve(input_stream=incoming, output_stream=outgoing)
            except BaseException as exc:  # pragma: no cover
                serve_errors.append(exc)

        serve_thread = Thread(target=run_serve, daemon=True)
        serve_thread.start()

        try:
            with os.fdopen(write_fd, "wb") as writer:
                writer.write(
                    _wire(
                        INITIALIZE,
                        {
                            "type": "event",
                            "id": "ev-1",
                            "sequence": 1,
                            "node_id": "lbl",
                            "event": "click",
                            "action": "work",
                            "payload": {},
                        },
                    )
                )
                writer.flush()
                self.assertTrue(worker_entered.wait(timeout=5.0))
            # Closing writer sends EOF without a shutdown message.
            serve_thread.join(timeout=0.05)
            # Background task must NOT be cancelled while worker is still running.
            self.assertFalse(bg_cancelled.is_set())
            release_worker.set()
            serve_thread.join(timeout=5.0)
            self.assertFalse(serve_thread.is_alive())
        finally:
            release_worker.set()
            incoming.close()

        self.assertEqual(serve_errors, [])
        self.assertTrue(bg_cancelled.is_set())
        assert app.loop_ref is not None
        self.assertTrue(app.loop_ref.is_closed())
        self.assertEqual(events_order, ["shutdown_ran", "worker_finished", "bg_cancelled"])


class RunReversePipeTests(unittest.TestCase):
    def test_serve_configures_mmap_transport_from_initialize_credentials(self):
        with tempfile.TemporaryDirectory() as tmp:
            dataset = Dataset.from_mapping({"x": [1.0, 2.0], "y": [3.0, 4.0]}, id="wave")
            init = {
                "type": "initialize",
                "session_version": 1,
                "capabilities": ["events", "patches", "datasets", "resource_mmap_frames"],
                "resource_directory": tmp,
                "resource_token": "tok-123",
            }
            captured_dirs: list[Path | None] = []
            captured_tokens: list[str | None] = []

            class MmapApp(App):
                def on_session_ready(self, context: SessionContext) -> None:
                    captured_dirs.append(context._resource_directory)
                    captured_tokens.append(context._resource_token)
                    context.publish_dataset(dataset)

            incoming = io.BytesIO(_wire(init, SHUTDOWN))
            outgoing = io.BytesIO()
            with patch.dict(os.environ, {}, clear=False):
                os.environ.pop("GPUI_TOOLKIT_RESOURCE_DIR", None)
                os.environ.pop("GPUI_TOOLKIT_RESOURCE_TOKEN", None)
                MmapApp(title="Mmap", root={"kind": "text", "id": "t", "text": "ok"}).serve(
                    input_stream=incoming, output_stream=outgoing
                )

            self.assertEqual(captured_dirs, [Path(tmp).resolve()])
            self.assertEqual(captured_tokens, ["tok-123"])
            messages = [json.loads(line) for line in outgoing.getvalue().splitlines()]
            mapped = [m for m in messages if m["type"] == "mapped_dataset_frame"]
            self.assertEqual(len(mapped), 1)
            self.assertEqual(mapped[0]["session_token"], "tok-123")
            self.assertTrue((Path(tmp) / mapped[0]["filename"]).is_file())

    def test_run_uses_gpui_serve_preserving_argv_and_module_state(self):
        package_root = Path(__file__).resolve().parents[1]
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            resource_dir = tmp_path / "mmap"
            resource_dir.mkdir()
            fake_host = tmp_path / "gpui-python-host"
            fake_host.write_text(
                textwrap.dedent(
                    f"""\
                    #!{sys.executable}
                    import json
                    import sys

                    assert sys.argv[1:] == ["--gpui-serve"], f"unexpected host args: {{sys.argv!r}}"
                    sys.stdout.write(json.dumps({{
                        "type": "initialize",
                        "session_version": 1,
                        "capabilities": ["events", "patches", "resource_mmap_frames"],
                        "resource_directory": {str(resource_dir)!r},
                        "resource_token": "pipe-secret",
                    }}) + "\\n")
                    sys.stdout.flush()

                    ready = json.loads(sys.stdin.readline())
                    snapshot = json.loads(sys.stdin.readline())
                    assert ready["type"] == "ready"
                    assert snapshot["type"] == "snapshot"
                    assert snapshot["app_ir"]["chrome"] == "none"

                    sys.stdout.write(json.dumps({{
                        "type": "event",
                        "id": "ev-1",
                        "sequence": 1,
                        "node_id": "lbl",
                        "event": "click",
                        "action": "inspect",
                        "payload": {{}},
                    }}) + "\\n")
                    sys.stdout.flush()

                    patch_msg = json.loads(sys.stdin.readline())
                    assert patch_msg["type"] == "patch"
                    assert patch_msg["ops"][0]["value"] == {{
                        "argv": ["--preset", "dark", "--count", "3"],
                        "imports": 1,
                        "token": "pipe-secret",
                    }}

                    sys.stdout.write(json.dumps({{"type": "shutdown", "reason": "done"}}) + "\\n")
                    sys.stdout.flush()
                    """
                ),
                encoding="utf-8",
            )
            fake_host.chmod(0o755)

            app_script = tmp_path / "user_app.py"
            app_script.write_text(
                textwrap.dedent(
                    """\
                    import sys
                    from gpui_toolkit import App

                    IMPORT_COUNT = 0
                    IMPORT_COUNT += 1

                    class UserApp(App):
                        def on_action(self, event, context):
                            context.patch([{
                                "op": "set",
                                "id": "lbl",
                                "property": "value",
                                "value": {
                                    "argv": sys.argv[1:],
                                    "imports": IMPORT_COUNT,
                                    "token": context._resource_token,
                                },
                            }], request_id=event.id)

                    UserApp(
                        title="User App",
                        root={"kind": "text", "id": "lbl", "text": "start"},
                        chrome="none",
                    ).run()
                    print("RETURNED_CLEANLY")
                    """
                ),
                encoding="utf-8",
            )

            env = os.environ.copy()
            env["PYTHONPATH"] = os.pathsep.join(
                v for v in (str(package_root), env.get("PYTHONPATH")) if v
            )
            env["GPUI_TOOLKIT_HOST"] = str(fake_host)
            for key in ("GPUI_TOOLKIT_SESSION", "GPUI_TOOLKIT_EMBEDDED_SESSION", "GPUI_TOOLKIT_EXEC", "GPUI_TOOLKIT_DUMP_IR"):
                env.pop(key, None)

            result = subprocess.run(
                [sys.executable, str(app_script), "--preset", "dark", "--count", "3"],
                env=env,
                capture_output=True,
                text=True,
                timeout=10,
                check=False,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("RETURNED_CLEANLY", result.stdout)

    def test_run_raises_on_nonzero_host_exit_and_terminates_hung_host(self):
        app = App(title="Exit Test", root={"kind": "text", "id": "t", "text": "x"})

        proc = MagicMock()
        proc.stdin = io.BytesIO()
        proc.stdout = io.BytesIO(_wire(INITIALIZE, SHUTDOWN))
        proc.returncode = 7
        proc.wait.return_value = 7

        with (
            patch("gpui_toolkit.app._host_binary", return_value="/usr/bin/gpui-python-host"),
            patch("gpui_toolkit.app.subprocess.Popen", return_value=proc) as popen_mock,
        ):
            with self.assertRaisesRegex(RuntimeError, "status 7"):
                app.run()
        popen_mock.assert_called_once_with(
            ["/usr/bin/gpui-python-host", "--gpui-serve"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
        )

        hung_proc = MagicMock()
        hung_proc.stdin = io.BytesIO()
        hung_proc.stdout = io.BytesIO(_wire(INITIALIZE, SHUTDOWN))
        hung_proc.returncode = -9
        hung_proc.wait.side_effect = [
            subprocess.TimeoutExpired(cmd="host", timeout=5.0),
            subprocess.TimeoutExpired(cmd="host", timeout=2.0),
            -9,
        ]
        with (
            patch("gpui_toolkit.app._host_binary", return_value="/usr/bin/gpui-python-host"),
            patch("gpui_toolkit.app.subprocess.Popen", return_value=hung_proc),
        ):
            with self.assertRaisesRegex(RuntimeError, "status -9"):
                app.run()
        hung_proc.terminate.assert_called_once()
        hung_proc.kill.assert_called_once()

    def test_run_execv_fallback_preserves_argv_for_env_or_legacy_host(self):
        app = App(title="Exec Fallback", root={"kind": "text", "id": "t", "text": "x"})
        fake_argv = ["/tmp/demo_script.py", "--preset", "dark", "--port", "8080"]
        expected_script = str(Path(fake_argv[0]).resolve())

        with (
            patch.object(sys, "argv", fake_argv),
            patch("gpui_toolkit.app._host_binary", return_value="/opt/bin/gpui-python-host"),
            patch.dict(os.environ, {"GPUI_TOOLKIT_EXEC": "1"}),
            patch("gpui_toolkit.app.os.execv") as execv_mock,
        ):
            app.run()
        execv_mock.assert_called_once_with(
            "/opt/bin/gpui-python-host",
            ["/opt/bin/gpui-python-host", expected_script, "--preset", "dark", "--port", "8080"],
        )

        with (
            patch.object(sys, "argv", fake_argv),
            patch("gpui_toolkit.app._host_binary", return_value="/opt/bin/gpui-python-showcase"),
            patch.dict(os.environ, {}, clear=False),
            patch("gpui_toolkit.app.os.execv") as execv_mock,
        ):
            os.environ.pop("GPUI_TOOLKIT_EXEC", None)
            app.run()
        execv_mock.assert_called_once_with(
            "/opt/bin/gpui-python-showcase",
            ["/opt/bin/gpui-python-showcase", expected_script, "--preset", "dark", "--port", "8080"],
        )

    def test_close_guard_handles_close_requested_and_dispatches_cancel_or_confirm(self):
        class GuardedApp(App):
            def __init__(self, *, allow_close: bool) -> None:
                super().__init__(
                    title="Guarded",
                    root={"kind": "text", "id": "doc", "text": "unsaved"},
                )
                self.allow_close = allow_close

            def on_action(self, event: Event, context: SessionContext) -> None:
                if event.event == "close_requested":
                    if self.allow_close:
                        context.command("close-1", "window.confirm_close")
                    else:
                        context.command("close-1", "window.cancel_close")

        close_event = {
            "type": "event",
            "id": "ev-close",
            "sequence": 1,
            "node_id": "window",
            "event": "close_requested",
            "action": "window_close_requested",
            "payload": {"active_jobs": False, "close_guard": True},
        }

        out_cancel = io.BytesIO()
        GuardedApp(allow_close=False).serve(
            input_stream=io.BytesIO(_wire(INITIALIZE, close_event, SHUTDOWN)),
            output_stream=out_cancel,
        )
        cmds_cancel = [
            json.loads(line)["command"]
            for line in out_cancel.getvalue().splitlines()
            if json.loads(line).get("type") == "command"
        ]
        self.assertEqual(cmds_cancel, ["window.cancel_close"])

        out_confirm = io.BytesIO()
        GuardedApp(allow_close=True).serve(
            input_stream=io.BytesIO(_wire(INITIALIZE, close_event, SHUTDOWN)),
            output_stream=out_confirm,
        )
        cmds_confirm = [
            json.loads(line)["command"]
            for line in out_confirm.getvalue().splitlines()
            if json.loads(line).get("type") == "command"
        ]
        self.assertEqual(cmds_confirm, ["window.confirm_close"])


if __name__ == "__main__":
    unittest.main()
