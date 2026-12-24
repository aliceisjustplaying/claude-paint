import hashlib
import importlib.util
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import sys
import tempfile
import threading
import unittest
from unittest.mock import patch


REPO = Path(__file__).resolve().parents[2]
RUNNERS = (REPO / "atelier/house/r21_chains.py",
           REPO / "scripts/tests/fixtures/r41/r21_chains.py",
           REPO / "notes/round29/runner/r21_chains.py")


class HouseCleanupTests(unittest.TestCase):
    def setUp(self):
        self.ps = shutil.which("ps")
        self.sleep = shutil.which("sleep")
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        prepare = runpy.run_path(str(REPO / "scripts/prepare_friedrich_studio"))
        self.runners = list(RUNNERS)
        for i, path in enumerate(RUNNERS[:-1]):
            generated = self.root / f"generated-{i}.py"
            generated.write_text(prepare["corrected_runner"](path.read_text()))
            self.runners.append(generated)
        self.studio = self.root / "studio"
        self.events = self.root / "events.jsonl"
        self.bin = self.root / "bin"
        self.bin.mkdir()
        self.tool("ps", f"print('424242 ' + ('31:00 ' if 'etime=' in sys.argv[-1] else '') + {str(self.studio / 'bin/easel')!r} + ' paint')")
        self.tool("kill", "pass")
        self.tool("lsof", "pass")
        self.env = patch.dict(os.environ, PATH=str(self.bin))
        self.env.start()
        self.addCleanup(self.env.stop)

    def tool(self, name, action):
        path = self.bin / name
        path.write_text(f"#!{sys.executable}\nimport json, sys\n"
                        f"with open({str(self.events)!r}, 'a') as events:\n"
                        f"    events.write(json.dumps([{name!r}, *sys.argv[1:]]) + '\\n')\n"
                        f"{action}\n")
        path.chmod(0o755)

    def runner(self, path):
        spec = importlib.util.spec_from_file_location("house_cleanup_runner", path)
        runner = importlib.util.module_from_spec(spec)
        with patch.dict(sys.modules), \
             patch.object(sys, "path", [str(path.parent), str(REPO / "notes/round29/runner"), *sys.path]):
            sys.modules.pop("painting_chunks", None)
            spec.loader.exec_module(runner)
        return runner

    def test_stop_leftovers_uses_ps_from_path(self):
        for path in self.runners:
            with self.subTest(runner=str(path)):
                self.events.write_text("")
                runner = self.runner(path)
                with patch.object(runner, "log"):
                    runner.stop_leftovers(self.studio)
                self.assertEqual([json.loads(line) for line in self.events.read_text().splitlines()],
                                 [["ps", "-Ao", "pid=,command="], ["kill", "424242"]])

    def test_house_and_r41_fixture_have_the_same_runner(self):
        self.assertEqual(RUNNERS[0].read_bytes(), RUNNERS[1].read_bytes())

    def test_crash_budget_counts_stalls_and_keeps_a_hard_ceiling(self):
        for path in self.runners:
            with self.subTest(runner=str(path)):
                runner = self.runner(path)
                def crash(k, marks=0):
                    return dict(sitting=k, status="crashed", reviewed=True, effects_before=k,
                                effects_after=k + marks, chunks_before=k, chunks_after=k + 1)
                history = [crash(k, 1) for k in range(1, 7)]
                self.assertEqual(runner.crash_counts(history), (0, 6))
                self.assertEqual(runner.next_step(history), ("new", 7))
                self.assertIsNone(runner.next_step(history + [crash(k, 1) for k in range(7, 13)])[0])
                stalled = [crash(k) for k in range(1, 6)]
                self.assertEqual(runner.next_step(stalled), ("new", 6))
                self.assertIsNone(runner.next_step(stalled + [dict(crash(6), effects_after=None)])[0])
                self.assertEqual(runner.crash_counts(stalled + [crash(6, 1)]), (0, 6))
                for state in ("limited", "interrupted"):
                    last = dict(crash(6), status=state, worked=True, sessions=["saved"])
                    self.assertEqual(runner.next_step(stalled + [last]), ("continue", 6))
                clean = dict(crash(7), status="completed")
                self.assertIn("done", runner.next_step(history + [clean])[1])
                self.assertEqual(runner.next_step([clean, crash(8, 1)]), ("new", 9))

    def test_finishing_requires_the_latest_completed_sitting_to_paint_and_be_called_finished(self):
        for path in self.runners:
            with self.subTest(runner=str(path)):
                runner = self.runner(path)
                painted = dict(sitting=1, status="completed", effects_before=1, effects_after=2,
                               critic_verdict="finished", critic_count=1, final="The light holds.")
                council_painted = dict(painted, critic_count=2)
                self.assertEqual(runner.return_message([painted]), runner.FINISHING_MESSAGE)
                self.assertEqual(runner.return_message([painted, dict(status="crashed")]), runner.FINISHING_MESSAGE)
                self.assertEqual(runner.return_message([council_painted]), runner.FINISHING_MESSAGE_COUNCIL)
                self.assertNotIn("The light holds.", runner.return_message([painted]))
                self.assertNotIn("The light holds.", runner.return_message([council_painted]))
                no_critic = dict(sitting=1, status="completed", effects_before=1, effects_after=2,
                                 critic_verdict=None, open_passages_none=True, final="Quiet.")
                self.assertEqual(runner.return_message([no_critic]), runner.FINISHING_MESSAGE_SELF)
                self.assertEqual(runner.next_step([painted]), ("new", 2))
                for changed in (dict(critic_verdict="not finished"), dict(critic_verdict=None, open_passages_none=False),
                                dict(effects_after=1, critic_verdict="finished")):
                    ordinary = dict(painted, **changed)
                    self.assertTrue(runner.return_message([ordinary]).startswith(runner.SITTING_MESSAGE))
                    self.assertTrue(runner.return_message([painted, ordinary]).startswith(runner.SITTING_MESSAGE))
                self.assertEqual(runner.return_message([]), runner.SITTING_MESSAGE)
                model = dict(env={"CUSTOM": "kept"})
                for message in (runner.SITTING_MESSAGE, runner.FINISHING_MESSAGE,
                                runner.FINISHING_MESSAGE_COUNCIL, runner.FINISHING_MESSAGE_SELF):
                    self.assertEqual(runner.painter_env(model, message),
                                     dict(CUSTOM="kept", PAINTER_SITTING_RECOVERY="1", PAINTER_OPEN_PASSAGES="1"))
                self.assertEqual(runner.painter_env(model, runner.PAINTER_MSG), dict(CUSTOM="kept"))
                self.assertEqual(runner.painter_env(model, runner.CONTINUE_MESSAGE, painted=True),
                                 dict(CUSTOM="kept", PAINTER_SITTING_PAINTED="1"))

    def test_explicit_finish_painting_finishes_in_any_sitting_and_zero_marks_alone_does_not(self):
        for path in self.runners:
            with self.subTest(runner=str(path)):
                runner = self.runner(path)
                painted_and_finished = dict(sitting=1, status="completed", effects_before=0, effects_after=5, finished=True)
                step, why = runner.next_step([painted_and_finished])
                self.assertIsNone(step)
                self.assertIn("finish_painting", why)
                zero_marks_not_finished = dict(sitting=2, status="completed", effects_before=5, effects_after=5,
                                               reviewed=True, finished=False, critic_verdict=None)
                self.assertEqual(runner.next_step([zero_marks_not_finished]), ("new", 3))
                self.assertEqual(runner.return_message([zero_marks_not_finished]), runner.FINISHING_MESSAGE_SELF)

    def test_painting_after_a_finished_verdict_invalidates_it_even_when_the_sitting_crashes(self):
        for path in self.runners:
            with self.subTest(runner=str(path)):
                runner = self.runner(path)
                painted = dict(sitting=1, status="completed", effects_before=1, effects_after=2,
                               critic_verdict="finished", final="The light holds.")
                for counts in (dict(effects_before=2, effects_after=3),
                               dict(effects_before=None, effects_after=None, chunks_before=2, chunks_after=3),
                               dict(painting_before=2, painting_after=3)):
                    crashed = dict(sitting=2, status="crashed", **counts)
                    history = [painted, crashed, dict(sitting=3, status="crashed")]
                    self.assertEqual(runner.next_step(history), ("new", 4))
                    self.assertEqual(runner.return_message(history),
                                     runner.SITTING_MESSAGE + "\n\nYour previous sitting's reply:\nThe light holds.")
                    fresh = dict(painted, sitting=4, effects_before=3, effects_after=4)
                    self.assertEqual(runner.return_message([*history, fresh]), runner.FINISHING_MESSAGE)

    def test_critic_verdict_parses_single_and_council_notes_and_rejects_failed_or_stale(self):
        notes = self.studio / "notes/critic.md"
        notes.parent.mkdir(parents=True)
        failed = self.studio / "out/easel/critic-visit.failed"
        for path in self.runners:
            with self.subTest(runner=str(path)):
                runner = self.runner(path)
                notes.unlink(missing_ok=True)
                failed.unlink(missing_ok=True)
                self.assertIsNone(runner.critic_verdict(self.studio, 100))
                for line, expected in (("Verdict: finished", "finished"),
                                       (" **VERDICT: NOT   FINISHED**. ", "not finished"),
                                       ("`Verdict: finished`!", "finished"),
                                       ("The light holds.\nVerdict: finished", None),
                                       ("Verdict: finished eventually", None)):
                    notes.write_text(runner.CRITIC_SITTING_HEADER + "\n\n" + line)
                    os.utime(notes, (200, 200))
                    self.assertEqual(runner.critic_verdict(self.studio, 200), expected)
                    self.assertIsNone(runner.critic_verdict(self.studio, 201))
                # Two-critic council format: unanimous finished, split, and partial/unavailable
                notes.write_text(runner.CRITIC_SITTING_HEADER + "\n\nTwo independent readings.\n\n## Critic A\n\nVerdict: finished\nGood.\n\n## Critic B\n\n**Verdict: finished.**\nStrong.\n")
                os.utime(notes, (200, 200))
                self.assertEqual(runner.critic_verdicts(self.studio, 200), ["finished", "finished"])
                self.assertEqual(runner.critic_verdict(self.studio, 200), "finished")
                notes.write_text(runner.CRITIC_SITTING_HEADER + "\n\nTwo independent readings.\n\n## Critic A\n\nVerdict: finished\nGood.\n\n## Critic B\n\nVerdict: not finished\nFix sky.\n")
                os.utime(notes, (200, 200))
                self.assertEqual(runner.critic_verdicts(self.studio, 200), ["finished", "not finished"])
                self.assertEqual(runner.critic_verdict(self.studio, 200), "not finished")
                notes.write_text(runner.CRITIC_SITTING_HEADER + "\n\nOnly one.\n\n## Critic A\n\nVerdict: finished\nGood.\n\n## Critic B\n\nVisit unavailable.\n")
                os.utime(notes, (200, 200))
                self.assertEqual(runner.critic_verdicts(self.studio, 200), ["finished", None])
                self.assertIsNone(runner.critic_verdict(self.studio, 200))
                # Three-critic council format: unanimous finished vs split on Critic C
                notes.write_text(runner.CRITIC_SITTING_HEADER + "\n\nThree independent readings.\n\n## Critic A\n\nVerdict: finished\nGood.\n\n## Critic B\n\nVerdict: finished\nStrong.\n\n## Critic C\n\nVerdict: not finished\nRework sky.\n")
                os.utime(notes, (200, 200))
                self.assertEqual(runner.critic_verdicts(self.studio, 200), ["finished", "finished", "not finished"])
                self.assertEqual(runner.critic_verdict(self.studio, 200), "not finished")
                # Fresh asked visit counts when no visit failure marker exists (supports H3 unchanged-canvas skip)
                notes.write_text(runner.CRITIC_ASKED_HEADER + "\n\nVerdict: finished\n")
                os.utime(notes, (200, 200))
                self.assertEqual(runner.critic_verdict(self.studio, 200), "finished")
                failed.parent.mkdir(parents=True, exist_ok=True)
                failed.write_text("")
                self.assertIsNone(runner.critic_verdict(self.studio, 200))
                failed.unlink()

    def test_round29_close_failure_keeps_server_and_retries_only_finalization(self):
        for i, path in enumerate(self.runners):
            with self.subTest(runner=str(path)):
                runner = self.runner(path)
                rd = self.root / f"run-{i}/OPUS"
                rd.mkdir(parents=True)
                final = rd / "sitting-final.txt"
                final.write_text("A finished painting")
                sittings = [dict(sitting=1, status="completed", exit=0, reviewed=True,
                                 painting_before=1, painting_after=1, final_file=str(final))]
                runner.save_sittings(rd, 1, sittings)
                self.studio.joinpath("bin").mkdir(parents=True, exist_ok=True)
                self.studio.joinpath("bin/easel").touch()
                reason = runner.next_step(sittings)[1]
                outcome_path = rd / "p1_outcome.json"
                with patch.object(runner, "log"), \
                     patch.object(runner, "LANES", {"OPUS": {"model": {}}}), \
                     patch.object(runner, "open_easel") as opened, \
                     patch.object(runner, "run") as painter, \
                     patch.object(runner, "stop_leftovers") as cleanup, \
                     patch.object(runner.subprocess, "run", return_value=subprocess.CompletedProcess([], 1, "", "checkpoint disk full")):
                    self.assertIsNone(runner.paint("OPUS", 1, self.studio, rd))
                    cleanup.assert_not_called()
                    outcome = json.loads(outcome_path.read_text())
                    self.assertEqual(outcome["status"], "finalization_failed")
                    self.assertEqual(outcome["reason"], reason)
                    self.assertIn("checkpoint disk full", outcome["error"])
                    self.assertIsInstance(outcome["finished_at"], (int, float))
                    self.assertFalse((rd / "p1.painted").exists())
                    outcome["finished_at"] = 1792656000.0
                    outcome_path.write_text(json.dumps(outcome))
                    replace = os.replace
                    published = []

                    def publish(source, target):
                        if Path(target) == outcome_path:
                            self.assertEqual(json.loads(Path(target).read_text()), published[-1] if published else outcome)
                            value = json.loads(Path(source).read_text())
                            self.assertEqual(value["finished_at"], outcome["finished_at"])
                            published.append(value)
                        replace(source, target)

                    with patch.object(runner.subprocess, "run", return_value=subprocess.CompletedProcess([], 0, "closed", "")), \
                         patch.object(runner.os, "replace", side_effect=publish) as replaced, \
                         patch.object(runner.os, "fsync", wraps=os.fsync) as synced:
                        self.assertEqual(runner.paint("OPUS", 1, self.studio, rd), sittings)
                    self.assertEqual(sum(Path(call.args[1]) == outcome_path for call in replaced.call_args_list), 2)
                    self.assertEqual([value["status"] for value in published], ["finalization_failed", "finished"])
                    self.assertEqual(published[0]["error"], "final save pending")
                    self.assertGreaterEqual(synced.call_count, 4)
                    self.assertFalse(list(rd.glob(".p1_outcome.*.tmp")))
                    cleanup.assert_called_once_with(self.studio)
                    opened.assert_not_called()
                    painter.assert_not_called()
                recovered = json.loads(outcome_path.read_text())
                self.assertEqual(recovered["status"], "finished")
                self.assertEqual(recovered["reason"], reason)
                self.assertIsNone(recovered["error"])
                self.assertEqual(recovered["finished_at"], outcome["finished_at"])
                self.assertTrue((rd / "p1.painted").exists())

    def test_round29_finished_rerun_preserves_verified_outcome_without_close(self):
        for i, path in enumerate(self.runners):
            with self.subTest(runner=str(path)):
                runner = self.runner(path)
                rd = self.root / f"run-{i}/OPUS"
                rd.mkdir(parents=True)
                final = rd / "sitting-final.txt"
                final.write_text("A finished painting")
                sittings = [dict(sitting=1, status="completed", exit=0, reviewed=True,
                                 painting_before=1, painting_after=1, final_file=str(final))]
                runner.save_sittings(rd, 1, sittings)
                outcome_path = rd / "p1_outcome.json"
                outcome = dict(status="finished", reason=runner.next_step(sittings)[1],
                               error=None, finished_at=1792656000.0)
                runner.write_outcome(rd, 1, outcome)
                (rd / "p1.painted").write_text("verified finish\n")
                with patch.object(runner, "LANES", {"OPUS": {"model": {}}}), \
                     patch.object(runner, "log"), \
                     patch.object(runner, "close_easel", return_value="no painting open") as close, \
                     patch.object(runner, "open_easel") as opened, \
                     patch.object(runner, "run") as painter:
                    self.assertEqual(runner.paint("OPUS", 1, self.studio, rd), sittings)
                close.assert_not_called()
                opened.assert_not_called()
                painter.assert_not_called()
                self.assertEqual(json.loads(outcome_path.read_text()), outcome)
                self.assertEqual((rd / "p1.painted").read_text(), "verified finish\n")

    def test_close_exit_42_does_not_certify_a_saved_painting(self):
        self.tool("timeout", "import os\nos.execv(sys.argv[2], sys.argv[2:])")
        for i, path in enumerate(self.runners):
            with self.subTest(runner=str(path)):
                runner = self.runner(path)
                rd = self.root / f"run-{i}/OPUS"
                rd.mkdir(parents=True)
                final = rd / "final.txt"
                final.write_text("A finished painting")
                runner.save_sittings(rd, 1, [dict(sitting=1, status="completed", reviewed=True,
                                                chunks_before=1, chunks_after=1, final_file=str(final))])
                easel = self.studio / "bin/easel"
                easel.parent.mkdir(parents=True, exist_ok=True)
                easel.write_text(f"#!{sys.executable}\nimport sys\nsys.stderr.write('checkpoint disk full')\nsys.exit(42)\n")
                easel.chmod(0o755)
                with patch.object(runner, "log"), \
                     patch.object(runner, "LANES", {"OPUS": {"model": {}}}), \
                     patch.object(runner, "stop_leftovers") as cleanup, \
                     patch.object(runner, "open_easel") as opened, \
                     patch.object(runner, "run") as painter:
                    self.assertIsNone(runner.paint("OPUS", 1, self.studio, rd))
                outcome = json.loads((rd / "p1_outcome.json").read_text())
                self.assertEqual(outcome["status"], "finalization_failed")
                self.assertIn("42", outcome["error"])
                self.assertIn("checkpoint disk full", outcome["error"])
                self.assertFalse((rd / "p1.painted").exists())
                cleanup.assert_not_called()
                opened.assert_not_called()
                painter.assert_not_called()

    def test_round29_interrupted_close_leaves_a_durable_finalization_trigger(self):
        for i, path in enumerate(self.runners):
            with self.subTest(runner=str(path)):
                runner = self.runner(path)
                rd = self.root / f"run-{i}/OPUS"
                rd.mkdir(parents=True)
                sittings = [dict(sitting=1, status="completed", exit=0, reviewed=True,
                                 painting_before=1, painting_after=1)]
                runner.save_sittings(rd, 1, sittings)
                with patch.object(runner, "log"), \
                     patch.object(runner, "LANES", {"OPUS": {"model": {}}}), \
                     patch.object(runner.time, "time", return_value=1792656000.0), \
                     patch.object(runner, "close_easel", side_effect=KeyboardInterrupt), \
                     patch.object(runner, "open_easel") as opened, \
                     patch.object(runner, "run") as painter, \
                     patch.object(runner, "stop_leftovers") as cleanup, \
                     self.assertRaises(KeyboardInterrupt):
                    runner.paint("OPUS", 1, self.studio, rd)
                self.assertEqual(json.loads((rd / "p1_outcome.json").read_text()),
                                 dict(status="finalization_failed", reason=runner.next_step(sittings)[1],
                                      error="final save pending", finished_at=1792656000.0))
                self.assertFalse((rd / "p1.painted").exists())
                opened.assert_not_called()
                painter.assert_not_called()
                cleanup.assert_not_called()

    def test_round29_close_missing_binary_and_timeout_do_not_kill_server(self):
        for path in self.runners:
            with self.subTest(runner=str(path)):
                runner = self.runner(path)
                for failure in [FileNotFoundError("missing easel"), subprocess.TimeoutExpired("easel close", 60)]:
                    with self.subTest(failure=str(failure)), \
                         patch.object(runner.subprocess, "run", side_effect=failure), \
                         patch.object(runner, "stop_leftovers") as cleanup:
                        self.assertIsInstance(runner.close_easel(self.studio), str)
                        cleanup.assert_not_called()

    def finalization_case(self, path, name):
        runner = self.runner(path)
        rd = self.root / name
        rd.mkdir(parents=True)
        final = rd / "sitting-final.txt"
        final.write_text("A finished painting")
        sittings = [dict(sitting=1, status="completed", exit=0, reviewed=True,
                         painting_before=1, painting_after=1, final_file=str(final))]
        runner.save_sittings(rd, 1, sittings)
        return runner, rd, sittings

    def test_finalization_recovers_after_close_succeeded_without_publishing_success(self):
        for i, path in enumerate(p for p in self.runners if p != RUNNERS[-1]):
            for failure in ("interrupted", "timeout"):
                with self.subTest(runner=str(path), failure=failure):
                    runner, rd, sittings = self.finalization_case(path, f"recovery-{i}-{failure}")
                    state = rd / "server"
                    state.write_text("open")
                    self.studio.joinpath("bin").mkdir(parents=True, exist_ok=True)
                    easel = self.studio / "bin/easel"
                    easel.write_text(f"#!{sys.executable}\nfrom pathlib import Path\nimport sys\n"
                                     f"state = Path({str(state)!r})\n"
                                     f"with open({str(self.events)!r}, 'a') as events:\n"
                                     "    events.write(sys.argv[1] + '\\n')\n"
                                     "if sys.argv[1] == 'open':\n    state.write_text('open')\n"
                                     "elif state.read_text() == 'open':\n    state.write_text('closed')\n"
                                     "else:\n    sys.stderr.write('no painting open: easel open')\n    sys.exit(1)\n")
                    easel.chmod(0o755)
                    self.events.write_text("")
                    write_outcome = runner.write_outcome
                    subprocess_run = subprocess.run

                    def interrupted_publish(rd, n, outcome):
                        if outcome["status"] == "finished":
                            raise KeyboardInterrupt
                        write_outcome(rd, n, outcome)

                    def timed_out_close(command, **options):
                        result = subprocess_run(command, **options)
                        if command[-1] == "close" and result.returncode == 0:
                            raise subprocess.TimeoutExpired(command, 60)
                        return result

                    with patch.object(runner, "log"), \
                         patch.object(runner, "LANES", {"OPUS": {"model": {}}}), \
                         patch.object(runner, "run") as painter, \
                         patch.object(runner, "stop_leftovers"):
                        if failure == "interrupted":
                            with patch.object(runner, "write_outcome", side_effect=interrupted_publish), \
                                 self.assertRaises(KeyboardInterrupt):
                                runner.paint("OPUS", 1, self.studio, rd)
                        else:
                            with patch.object(runner.subprocess, "run", side_effect=timed_out_close):
                                self.assertIsNone(runner.paint("OPUS", 1, self.studio, rd))
                        self.assertEqual(state.read_text(), "closed")
                        pending = json.loads((rd / "p1_outcome.json").read_text())
                        self.assertEqual(pending["status"], "finalization_failed")
                        self.assertEqual(runner.paint("OPUS", 1, self.studio, rd), sittings)
                        painter.assert_not_called()
                    self.assertEqual(self.events.read_text().splitlines(), ["close", "close", "open", "close"])
                    self.assertEqual(json.loads((rd / "p1_outcome.json").read_text()),
                                     dict(pending, status="finished", error=None))
                    self.assertEqual((rd / "p1_final.txt").read_text(), "A finished painting")

    def test_final_reply_failure_cannot_publish_success_and_retry_repairs_it(self):
        for i, path in enumerate(p for p in self.runners if p != RUNNERS[-1]):
            for failure in (OSError, KeyboardInterrupt):
                with self.subTest(runner=str(path), failure=failure.__name__):
                    runner, rd, sittings = self.finalization_case(path, f"reply-{i}-{failure.__name__}")
                    write_outcome = runner.write_outcome

                    def failed_copy(source, target):
                        Path(target).write_text("A partial reply")
                        raise failure("final reply publication failed")

                    def publish(rd, n, outcome):
                        if outcome["status"] == "finished":
                            self.assertEqual((rd / "p1_final.txt").read_text(), "A finished painting")
                            self.assertFalse((rd / "p1.painted").exists())
                        write_outcome(rd, n, outcome)

                    with patch.object(runner, "log"), \
                         patch.object(runner, "LANES", {"OPUS": {"model": {}}}), \
                         patch.object(runner, "close_easel", side_effect=[None, "no painting open", None]) as close, \
                         patch.object(runner, "open_easel", return_value=True) as opened, \
                         patch.object(runner, "run") as painter, \
                         patch.object(runner, "write_outcome", side_effect=publish):
                        with patch.object(runner.shutil, "copy", side_effect=failed_copy), \
                             self.assertRaises(failure):
                            runner.paint("OPUS", 1, self.studio, rd)
                        self.assertFalse((rd / "p1_final.txt").exists())
                        self.assertFalse(list(rd.glob(".p1_final.*.tmp")))
                        pending = json.loads((rd / "p1_outcome.json").read_text())
                        self.assertEqual(pending["status"], "finalization_failed")
                        self.assertFalse((rd / "p1.painted").exists())
                        self.assertEqual(runner.paint("OPUS", 1, self.studio, rd), sittings)
                        self.assertEqual(close.call_count, 3)
                        opened.assert_called_once_with(self.studio, "OPUS1")
                        painter.assert_not_called()
                    self.assertEqual(json.loads((rd / "p1_outcome.json").read_text()),
                                     dict(pending, status="finished", error=None))

    def test_finished_rerun_repairs_a_missing_or_partial_final_reply(self):
        for i, path in enumerate(p for p in self.runners if p != RUNNERS[-1]):
            runner, rd, sittings = self.finalization_case(path, f"finished-{i}")
            outcome = dict(status="finished", reason=runner.next_step(sittings)[1],
                           error=None, finished_at=1792656000.0)
            runner.write_outcome(rd, 1, outcome)
            for partial in (False, True):
                with self.subTest(runner=str(path), partial=partial):
                    if partial:
                        (rd / "p1_final.txt").write_text("A partial reply")
                    with patch.object(runner, "LANES", {"OPUS": {"model": {}}}), \
                         patch.object(runner, "close_easel") as close, \
                         patch.object(runner, "open_easel") as opened, \
                         patch.object(runner, "run") as painter:
                        self.assertEqual(runner.paint("OPUS", 1, self.studio, rd), sittings)
                    self.assertEqual((rd / "p1_final.txt").read_text(), "A finished painting")
                    self.assertEqual(json.loads((rd / "p1_outcome.json").read_text()), outcome)
                    self.assertEqual((rd / "p1.painted").read_text(),
                                     f"{outcome['finished_at']} {len(sittings)} record(s): {outcome['reason']}\n")
                    close.assert_not_called()
                    opened.assert_not_called()
                    painter.assert_not_called()

    def test_finished_rerun_leaves_an_already_correct_reply_untouched(self):
        for i, path in enumerate(p for p in self.runners if p != RUNNERS[-1]):
            with self.subTest(runner=str(path)):
                runner, rd, sittings = self.finalization_case(path, f"untouched-{i}")
                outcome = dict(status="finished", reason=runner.next_step(sittings)[1], finished_at=1792656000.0)
                runner.write_outcome(rd, 1, outcome)
                reply = rd / "p1_final.txt"
                reply.write_bytes(Path(sittings[-1]["final_file"]).read_bytes())
                before = reply.stat()
                with patch.object(runner, "LANES", {"OPUS": {"model": {}}}), \
                     patch.object(runner.shutil, "copy", side_effect=AssertionError("published reply overwritten")), \
                     patch.object(runner.os, "replace") as replaced:
                    self.assertEqual(runner.paint("OPUS", 1, self.studio, rd), sittings)
                replaced.assert_not_called()
                self.assertEqual((reply.stat().st_ino, reply.stat().st_mtime_ns), (before.st_ino, before.st_mtime_ns))
                self.assertEqual(reply.read_text(), "A finished painting")
                self.assertEqual(json.loads((rd / "p1_outcome.json").read_text()), outcome)

    def test_finished_reply_repairs_are_atomic_even_when_interrupted(self):
        for i, path in enumerate(p for p in self.runners if p != RUNNERS[-1]):
            for failure in (OSError, KeyboardInterrupt):
                for stage in ("fsync", "replace"):
                    with self.subTest(runner=str(path), failure=failure.__name__, stage=stage):
                        runner, rd, sittings = self.finalization_case(path, f"atomic-{i}-{failure.__name__}-{stage}")
                        outcome = dict(status="finished", reason=runner.next_step(sittings)[1], finished_at=1792656000.0)
                        runner.write_outcome(rd, 1, outcome)
                        reply = rd / "p1_final.txt"
                        reply.write_text("An old partial reply")
                        replace = os.replace

                        def publish(source, target):
                            self.assertEqual(Path(target), reply)
                            self.assertEqual(reply.read_text(), "An old partial reply")
                            self.assertEqual(json.loads((rd / "p1_outcome.json").read_text()), outcome)
                            self.assertEqual(Path(source).read_text(), "A finished painting")
                            replace(source, target)

                        with patch.object(runner, "LANES", {"OPUS": {"model": {}}}), \
                             patch.object(runner, "close_easel") as close, \
                             patch.object(runner, "open_easel") as opened, \
                             patch.object(runner, "run") as painter:
                            with patch.object(runner.os, stage, side_effect=failure("publication interrupted")), \
                                 self.assertRaises(failure):
                                runner.paint("OPUS", 1, self.studio, rd)
                            self.assertEqual(reply.read_text(), "An old partial reply")
                            self.assertEqual(json.loads((rd / "p1_outcome.json").read_text()), outcome)
                            self.assertFalse((rd / "p1.painted").exists())
                            self.assertFalse(list(rd.glob(".p1_final.*.tmp")))
                            with patch.object(runner.os, "replace", side_effect=publish) as replaced, \
                                 patch.object(runner.os, "fsync", wraps=os.fsync) as synced:
                                self.assertEqual(runner.paint("OPUS", 1, self.studio, rd), sittings)
                            replaced.assert_called_once()
                            self.assertEqual(synced.call_count, 2)
                            close.assert_not_called()
                            opened.assert_not_called()
                            painter.assert_not_called()
                        self.assertEqual(reply.read_text(), "A finished painting")
                        self.assertFalse(list(rd.glob(".p1_final.*.tmp")))

    def test_legacy_finished_outcome_repairs_marker_using_outcome_mtime(self):
        for i, path in enumerate(p for p in self.runners if p != RUNNERS[-1]):
            with self.subTest(runner=str(path)):
                runner, rd, sittings = self.finalization_case(path, f"legacy-{i}")
                outcome = dict(status="finished", reason=runner.next_step(sittings)[1])
                outcome_path = rd / "p1_outcome.json"
                runner.write_outcome(rd, 1, outcome)
                os.utime(outcome_path, (1792656000.0, 1792656000.0))
                with patch.object(runner, "LANES", {"OPUS": {"model": {}}}), \
                     patch.object(runner, "close_easel") as close, \
                     patch.object(runner, "open_easel") as opened, \
                     patch.object(runner, "run") as painter:
                    self.assertEqual(runner.paint("OPUS", 1, self.studio, rd), sittings)
                    self.assertEqual(runner.paint("OPUS", 1, self.studio, rd), sittings)
                close.assert_not_called()
                opened.assert_not_called()
                painter.assert_not_called()
                self.assertEqual((rd / "p1_final.txt").read_text(), "A finished painting")
                self.assertEqual((rd / "p1.painted").read_text(),
                                 f"1792656000.0 {len(sittings)} record(s): {outcome['reason']}\n")
                self.assertEqual(json.loads(outcome_path.read_text()), outcome)
                self.assertEqual(outcome_path.stat().st_mtime, 1792656000.0)

    def test_executed_effects_not_source_tokens_decide_whether_to_continue(self):
        for path in self.runners:
            with self.subTest(runner=str(path)):
                runner = self.runner(path)
                chunks = ['canvas{}', 'b=brush("round",4)']
                before = self.effects(runner, chunks, [1, 0])
                chunks.append('function possible_mark() b:touch(850,100) end')
                after = self.effects(runner, chunks, [1, 0, 0])
                self.assertEqual(before, after)
                sitting = dict(sitting=1, status="completed", reviewed=True,
                               chunks_before=2, chunks_after=3, effects_before=before, effects_after=after)
                self.assertIsNone(runner.next_step([sitting])[0])
                chunks.append('b["touch"](b,850,100)')
                marked = self.effects(runner, chunks, [1, 0, 0, 1])
                self.assertEqual(marked, after + 1)
                self.assertEqual(runner.next_step([dict(sitting, sitting=2, chunks_before=3, chunks_after=4,
                                                        effects_before=after, effects_after=marked)]), ("new", 3))

    def effects(self, runner, chunks, counts):
        source = "".join(f"--@ chunk {i}\n{chunk}\n" for i, chunk in enumerate(chunks, 1))
        lua = self.studio / "paintings/lua/painting.lua"
        lua.parent.mkdir(parents=True, exist_ok=True)
        lua.write_text(source)
        evidence = self.studio / "out/easel/painting/painting-effects.json"
        evidence.parent.mkdir(parents=True, exist_ok=True)
        evidence.write_text(json.dumps(dict(source_sha256=hashlib.sha256(source.encode()).hexdigest(),
                                           mark_effects=counts)))
        return runner.count_painting(self.studio)

    def review_session(self, actions):
        session = self.root / "review.jsonl"
        messages = []
        for i, (name, args) in enumerate(actions):
            messages.extend([
                dict(role="assistant", content=[dict(type="toolCall", id=str(i), name=name, arguments=args)]),
                dict(role="toolResult", toolCallId=str(i), toolName=name, isError=False,
                     content=[dict(type="image", data="fixture", mimeType="image/png")] if name == "look"
                     else [dict(type="text", text="0")]),
            ])
        session.write_text("\n".join(json.dumps(dict(message=m)) for m in messages))
        return session

    def test_scratch_views_do_not_establish_painting_review(self):
        for path in self.runners:
            with self.subTest(runner=str(path)):
                runner = self.runner(path)
                session = self.review_session([
                    ("look", {"scratch": True}),
                    ("look", {"scratch": True, "crop": "0,0,100,100"}),
                ])
                sitting = dict(sitting=2, status="completed", effects_before=1, effects_after=1,
                               chunks_before=2, chunks_after=2, reviewed=runner.session_reviewed([session]))
                self.assertFalse(sitting["reviewed"])
                self.assertEqual(runner.next_step([sitting]), ("new", 3))

    def test_restart_during_backoff_preserves_wait_and_paint_then_reviews(self):
        for i, path in enumerate(self.runners):
            with self.subTest(runner=str(path)):
                runner = self.runner(path)
                rd = self.root / f"resuming-{i}"
                rd.mkdir()
                self.effects(runner, ["canvas{}"], [1])
                session = self.root / "review.jsonl"
                session.unlink(missing_ok=True)
                calls = []

                def painter(cmd, cwd, out, err, env=None):
                    calls.append(cmd[-1])
                    if len(calls) == 1:
                        self.effects(runner, ["canvas{}", "mark()"], [1, 7])
                        out.write_text("")
                        err.write_text("provider interrupted, retry in 180s")
                        return 1
                    self.assertEqual(len(calls), 2)
                    self.assertEqual(env["PAINTER_SITTING_RECOVERY"], "1")
                    self.assertIn("2 saved chunks", cmd[-1])
                    self.assertEqual(runner.count_painting(cwd), 8)
                    self.review_session([("look", {}), ("look", {"crop": "0,0,100,100"})])
                    marker = cwd / "out/easel/finished.json"
                    marker.parent.mkdir(parents=True, exist_ok=True)
                    marker.write_text('{"at": "2026-01-01T00:00:00Z"}\n')
                    out.write_text("Finished")
                    err.write_text("")
                    return 0

                (self.studio / "out/easel/finished.json").unlink(missing_ok=True)
                with patch.object(runner, "log"), \
                     patch.object(runner, "LANES", {"OPUS": {"model": runner.OPUS}}), \
                     patch.object(runner, "open_easel", return_value=True), \
                     patch.object(runner, "close_easel", return_value=None), \
                     patch.object(runner, "stop_leftovers"), \
                     patch.object(runner, "session_dir", return_value=self.root), \
                     patch.object(runner, "run", side_effect=painter), \
                     patch.object(runner.time, "time", return_value=1000) as clock, \
                     patch.object(runner.time, "sleep", side_effect=InterruptedError) as sleep:
                    with self.assertRaises(InterruptedError):
                        runner.paint("OPUS", 1, self.studio, rd)
                    sleep.assert_called_once_with(195)
                    self.assertEqual(runner.load_sittings(rd, 1)[0]["retry_at"], 1195)
                    clock.return_value = 1110
                    sleep.side_effect = None
                    saved = runner.paint("OPUS", 1, self.studio, rd)
                    sleep.assert_called_with(85)
                self.assertEqual([s["status"] for s in saved], ["crashed", "completed"])
                self.assertEqual(saved[1]["effects_before"], saved[0]["effects_after"])
                self.assertTrue(saved[1]["reviewed"])
                self.assertEqual(json.loads((rd / "p1_outcome.json").read_text())["status"], "finished")

    def test_query_after_review_finishes_without_another_sitting(self):
        for i, path in enumerate(self.runners):
            with self.subTest(runner=str(path)):
                runner = self.runner(path)
                rd = self.root / f"query-{i}"
                rd.mkdir()
                chunks = ['canvas{}', 'b=brush("round",4)']
                self.effects(runner, chunks, [1, 0])
                session = self.root / "review.jsonl"
                session.unlink(missing_ok=True)

                def painter(cmd, cwd, out, err, env=None):
                    self.assertFalse(session.exists(), "query-only review launched another sitting")
                    self.review_session([
                        ("look", {}), ("look", {"crop": "0,0,100,100"}),
                        ("paint", {"code": "print(clock())"}),
                    ])
                    self.effects(runner, chunks + ['print(clock())'], [1, 0, 0])
                    marker = cwd / "out/easel/finished.json"
                    marker.parent.mkdir(parents=True, exist_ok=True)
                    marker.write_text('{"at": "2026-01-01T00:00:00Z"}\n')
                    out.write_text("Finished")
                    err.write_text("")
                    return 0

                (self.studio / "out/easel/finished.json").unlink(missing_ok=True)
                with patch.object(runner, "log"), \
                     patch.object(runner, "LANES", {"OPUS": {"model": runner.OPUS}}), \
                     patch.object(runner, "open_easel", return_value=True), \
                     patch.object(runner, "close_easel", return_value=None), \
                     patch.object(runner, "stop_leftovers"), \
                     patch.object(runner, "session_dir", return_value=self.root), \
                     patch.object(runner, "run", side_effect=painter):
                    sittings = runner.paint("OPUS", 1, self.studio, rd)
                self.assertEqual(len(sittings), 1)
                self.assertTrue(sittings[0]["reviewed"])
                self.assertFalse(runner.added_painting(sittings[0]))
                self.assertEqual(json.loads((rd / "p1_outcome.json").read_text())["status"], "finished")

    def test_unavailable_effects_fall_back_to_chunks_not_classified_painting(self):
        for path in self.runners:
            for invalid in ("missing", "stale"):
                with self.subTest(runner=str(path), evidence=invalid):
                    runner = self.runner(path)
                    self.effects(runner, ['canvas{}', 'b["touch"](b,850,100)'], [1, 1])
                    evidence = self.studio / "out/easel/painting/painting-effects.json"
                    if invalid == "missing":
                        evidence.unlink()
                    else:
                        with (self.studio / "paintings/lua/painting.lua").open("a") as source:
                            source.write("-- stale evidence\n")
                    self.assertIsNone(runner.count_painting(self.studio))
                    for before, after in ((1, None), (None, 2), (None, None)):
                        sitting = dict(sitting=1, status="completed", reviewed=True,
                                       chunks_before=1, chunks_after=2, painting_before=1, painting_after=1,
                                       effects_before=before, effects_after=after)
                        self.assertEqual(runner.next_step([sitting]), ("new", 2))

    def test_stop_leftovers_matches_only_the_studio_executable(self):
        for path in self.runners:
            for keep_server in (False, True):
                for name in ("paint-studio-ab12", "paint studio-ab12"):
                    with self.subTest(runner=str(path), keep_server=keep_server, studio=name):
                        runner = self.runner(path)
                        studio = self.root / name
                        easel = studio / "bin/easel"
                        commands = [
                            f"101 {easel} paint",
                            f"102 {easel} serve painting",
                            f"118 {easel} session painting",
                            f"103 {studio}3/bin/easel paint",
                            f"104 /usr/bin/printf {easel} paint",
                            f"105 /usr/bin/editor {studio}/notes/easel_guide.md",
                            f"106 /usr/bin/python -c print('easel') {studio}",
                            f"107 {easel}-other paint",
                            f"108 {easel}/other paint",
                            f"109 /elsewhere{easel} paint",
                            f"110 /bin/sh -c {easel} paint",
                            f"111 {easel} paint finish_painting",
                            f"112 {easel} paint check_painting",
                            f"113 /repo/scripts/finish_painting {studio}/paintings/lua/painting.lua",
                            f"114 /repo/scripts/check_painting {studio} {studio}/out/easel",
                            f"115\t{easel}\tstatus",
                            f"116 {easel}",
                            f"{os.getpid()} {easel} paint",
                            f"0 {easel} paint",
                            f"1 {easel} paint",
                            f"-1 {easel} paint",
                            f"bad {easel} paint",
                            "117",
                            "",
                        ]
                        with patch.object(runner.subprocess, "run", return_value=subprocess.CompletedProcess([], 0, "\n".join(commands))) as run, \
                             patch.object(runner, "log"):
                            runner.stop_leftovers(studio, keep_server=keep_server)
                        killed = [call.args[0] for call in run.call_args_list[1:]]
                        expected = ["101", "115", "116"] if keep_server else ["101", "102", "118", "115", "116"]
                        self.assertEqual(killed, [["kill", pid] for pid in expected])

    @unittest.skipUnless(sys.platform.startswith("linux"), "uses Linux argv[0] process display")
    def test_stop_leftovers_terminates_only_the_matching_child(self):
        self.assertIsNotNone(self.ps)
        self.assertIsNotNone(self.sleep)
        sleep_args = ["--coreutils-prog=sleep", "60"] if Path(self.sleep).resolve().name == "coreutils" else ["60"]
        for path in self.runners:
            with self.subTest(runner=str(path)):
                studio = self.root / "paint-studio-ab12"
                commands = ([str(studio / "bin/easel"), *sleep_args],
                            [str(self.root / "paint-studio-ab123/bin/easel"), *sleep_args],
                            [f"/usr/bin/printf {studio}/bin/easel", *sleep_args])
                children = []
                try:
                    for command in commands:
                        children.append(subprocess.Popen(command, executable=self.sleep))
                    listing = subprocess.check_output([self.ps, "-p", ",".join(str(p.pid) for p in children),
                                                       "-o", "pid=,command="], text=True)
                    for command in commands:
                        self.assertIn(command[0], listing)
                    runner = self.runner(path)
                    by_pid = {str(p.pid): p for p in children}

                    def run(command, **options):
                        if command[0] == "ps":
                            return subprocess.CompletedProcess(command, 0, listing)
                        self.assertEqual(command[0], "kill")
                        self.assertIn(command[1], by_pid)
                        by_pid[command[1]].terminate()
                        return subprocess.CompletedProcess(command, 0)

                    with patch.object(runner.subprocess, "run", side_effect=run), patch.object(runner, "log"):
                        runner.stop_leftovers(studio)
                    self.assertEqual(children[0].wait(timeout=5), -15)
                    self.assertTrue(all(p.poll() is None for p in children[1:]))
                finally:
                    for child in children:
                        if child.poll() is None:
                            child.terminate()
                        child.wait(timeout=5)

    def test_watchdog_uses_ps_from_path(self):
        for path in self.runners:
            with self.subTest(runner=str(path)):
                self.events.write_text("")
                runner = self.runner(path)
                stop = threading.Event()
                with patch.object(runner, "A", self.root), \
                     patch.object(runner, "our_studios", return_value=[("lane1", "studio")]), \
                     patch.object(runner, "monitor_histories"), \
                     patch.object(runner, "log") as log, \
                     patch.object(stop, "wait", side_effect=lambda _: stop.set()):
                    runner.watchdog(stop)
                self.assertEqual([json.loads(line) for line in self.events.read_text().splitlines()],
                                 [["ps", "-Ao", "pid=,etime=,command="],
                                  ["lsof", "-a", "-d", "cwd", "-Fpn"], ["kill", "424242"]])
                self.assertEqual(log.call_count, 1)
                self.assertIn("WATCHDOG stopped 424242", log.call_args.args[0])

    def test_usage_limit_parses_iso_resets_and_codex_limits_without_double_subtracting(self):
        claude = (
            'Account quota exceeded: 5-hour subscription usage limit reached '
            '(resets 2026-12-24T02:40:00.000Z). 429 {"type":"error","error":{"type":"rate_limit_error"}}'
        )
        codex = "You have hit your ChatGPT usage limit (pro plan). Try again in ~42 min."
        reset_epoch = 1798080000.0  # 2026-12-24T02:40:00Z
        for path in self.runners:
            with self.subTest(runner=str(path)):
                runner = self.runner(path)
                self.assertTrue(runner.usage_limit(claude))
                self.assertTrue(runner.usage_limit(codex))
                self.assertTrue(runner.usage_limit("subscription_sharing_usage_limit_exceeded"))
                self.assertFalse(runner.usage_limit("Account quota exceeded: account credits exhausted. 429 {}"))
                self.assertFalse(runner.usage_limit("Account quota exceeded: account credits required. 429 {}"))
                self.assertFalse(runner.usage_limit("subscription_sharing_workplace_individual_usage_limit_exceeded"))
                # Relative reset subtracts elapsed time since sitting ended.
                self.assertEqual(runner.limit_reset_s(codex), 42 * 60)
                self.assertEqual(runner.first_probe_wait(codex, ended=1000, now=1600), 42 * 60 + 60 - 600)
                # Absolute ISO reset waits until reset + 60s from `now`, even after a runner restart.
                ended = reset_epoch - 36 * 60
                restarted = ended + 5 * 60
                self.assertAlmostEqual(runner.limit_reset_s(claude, now=ended), 36 * 60)
                self.assertAlmostEqual(runner.first_probe_wait(claude, ended=ended, now=ended), 37 * 60)
                self.assertAlmostEqual(runner.first_probe_wait(claude, ended=ended, now=restarted), 32 * 60)
                self.assertEqual(runner.first_probe_wait(claude, ended=ended, now=reset_epoch + 120), 0.0)
                # Past ISO reset on a live probe waits 60s instead of falling back to 30m.
                self.assertEqual(runner.limit_reset_s(claude, now=reset_epoch + 5), 0.0)

    def test_continued_sitting_after_usage_limit_tracks_painted_state(self):
        for i, path in enumerate(self.runners):
            with self.subTest(runner=str(path)):
                runner = self.runner(path)
                rd = self.root / f"limit-continue-{i}"
                rd.mkdir()
                self.effects(runner, ["canvas{}", "mark()"], [1, 3])
                session = self.root / f"limit-{i}.jsonl"
                session.write_text(json.dumps({"message": {"role": "assistant", "stopReason": "stop", "content": []}}) + "\n")
                sittings = [dict(
                    sitting=1, part=1, status="limited", start="2026-12-24 01:50:00", end="2026-12-24 02:04:00",
                    chunks_before=1, chunks_after=2, effects_before=1, effects_after=3,
                    sessions=[str(session)], worked=True,
                    error="Account quota exceeded: 5-hour subscription usage limit reached (resets 2026-12-24T02:40:00.000Z).",
                )]
                runner.save_sittings(rd, 1, sittings)
                seen_env = {}

                def fake_run(cmd, cwd, out, err, env=None):
                    seen_env.update(env or {})
                    if cmd[-1] == runner.CONTINUE_MESSAGE:
                        out.write_text("Done painting for now.")
                    else:
                        marker = cwd / "out/easel/finished.json"
                        marker.parent.mkdir(parents=True, exist_ok=True)
                        marker.write_text('{"at": "2026-12-24T02:50:00Z"}\n')
                        out.write_text("Finished.")
                    err.write_text("")
                    return 0

                (self.studio / "out/easel/finished.json").unlink(missing_ok=True)
                with patch.object(runner, "log"), \
                     patch.object(runner, "LANES", {"OPUS": {"model": runner.OPUS}}), \
                     patch.object(runner, "wait_out_limit", return_value=True) as waited, \
                     patch.object(runner, "open_easel", return_value=True), \
                     patch.object(runner, "close_easel", return_value=None), \
                     patch.object(runner, "stop_leftovers"), \
                     patch.object(runner, "session_dir", return_value=self.root), \
                     patch.object(runner, "run", side_effect=fake_run):
                    saved = runner.paint("OPUS", 1, self.studio, rd)
                waited.assert_called_once()
                self.assertEqual(seen_env.get("PAINTER_SITTING_PAINTED"), "1")
                self.assertEqual([s["status"] for s in saved], ["limited", "completed", "completed"])
                self.assertEqual(saved[1]["part"], 2)


if __name__ == "__main__":
    unittest.main()
