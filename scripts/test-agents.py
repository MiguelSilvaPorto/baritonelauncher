#!/usr/bin/env python3
"""Testes da limpeza de worktrees, dos submódulos, da fila e dos empréstimos do scripts/agents, num repositório temporário.

Uso: python3 scripts/test-agents.py
"""

import contextlib
import importlib.machinery
import importlib.util
import io
import json
import os
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest import mock

SCRIPT = Path(__file__).resolve().parent / "agents"
sys.dont_write_bytecode = True


def load():
    loader = importlib.machinery.SourceFileLoader("agents_script", str(SCRIPT))
    module = importlib.util.module_from_spec(importlib.util.spec_from_loader(loader.name, loader))
    loader.exec_module(module)
    return module


class GcTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.addCleanup(os.chdir, os.getcwd())
        base = Path(tmp.name).resolve()
        self.root = base / "repo"
        self.root.mkdir()
        # Nada do repositório ou da configuração de quem roda os testes entra aqui.
        env = {k: v for k, v in os.environ.items()
               if not k.startswith(("GIT_", "BARITONE_AGENTS", "AGENT_TASK"))}
        env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1", BARITONE_AGENTS_DELEGATED="1",
                   GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@example.invalid",
                   GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@example.invalid",
                   # Os submódulos dos testes são clonados de uma pasta local.
                   GIT_CONFIG_COUNT="1", GIT_CONFIG_KEY_0="protocol.file.allow", GIT_CONFIG_VALUE_0="always")
        patcher = mock.patch.dict(os.environ, env, clear=True)
        patcher.start()
        self.addCleanup(patcher.stop)
        os.chdir(self.root)
        self.sh("git", "init", "-q", "-b", "main")
        (self.root / "a.txt").write_text("a\n")
        self.sh("git", "add", ".")
        self.sh("git", "commit", "-q", "-m", "início")
        self.ag = load()
        self.trees = self.ag.worktrees_dir()

    def sh(self, *cmd, cwd=None):
        return subprocess.run(cmd, cwd=cwd or self.root, check=True, text=True, capture_output=True).stdout.strip()

    def run_agents(self, *argv):
        out = io.StringIO()
        with mock.patch.object(sys, "argv", ["agents", *argv]), \
                contextlib.redirect_stdout(out), contextlib.redirect_stderr(out):
            self.ag.main()
        return out.getvalue()

    def state(self):
        with self.ag.locked_state(write=False) as st:
            return st

    def edit_task(self, slug, **fields):
        with self.ag.locked_state() as st:
            st["tasks"][slug].update(fields)

    def around_git(self, match, before=None, after=None):
        """Roda before/after em volta do `git` cujos argumentos começam com match."""
        real = self.ag.git

        def fake(*args, **kw):
            hit = args[:len(match)] == match
            if hit and before:
                before()
            r = real(*args, **kw)
            if hit and after:
                after()
            return r
        return mock.patch.object(self.ag, "git", fake)

    def add_unowned(self, name, age_min):
        path = self.trees / name
        self.sh("git", "worktree", "add", "-q", "--detach", str(path), "main")
        old = time.time() - age_min * 60
        gitdir = Path(self.sh("git", "rev-parse", "--absolute-git-dir", cwd=path))
        for f in ("logs/HEAD", "HEAD"):
            if (gitdir / f).exists():
                os.utime(gitdir / f, (old, old))
        return path

    def add_submodule(self):
        """Coloca o submódulo `sub` na main, clonado de um repositório vizinho."""
        origin = self.root.parent / "sub-origin"
        origin.mkdir()
        self.sh("git", "init", "-q", "-b", "main", cwd=origin)
        self.commit(origin, "s.txt")
        self.sh("git", "submodule", "add", "-q", str(origin), "sub")
        self.sh("git", "commit", "-q", "-m", "submódulo")
        return origin

    def commit(self, repo, name):
        (repo / name).write_text(f"{name}\n")
        self.sh("git", "add", name, cwd=repo)
        self.sh("git", "commit", "-q", "-m", name, cwd=repo)

    def start_done(self, slug):
        """Tarefa concluída sem merge cujo worktree ficou."""
        self.run_agents("start", "claude", slug)
        self.edit_task(slug, status="done")

    def gc_plan(self):
        return [(kind, slug) for kind, slug, _, _ in self.ag.plan_gc(self.state(), idle_min=0)]

    def old_commits(self, age_min):
        when = f"{int(time.time() - age_min * 60)} +0000"
        with mock.patch.dict(os.environ, GIT_COMMITTER_DATE=when, GIT_AUTHOR_DATE=when):
            self.sh("git", "commit", "-q", "--amend", "--no-edit", "--reset-author")

    # ---- durante o start

    def test_worktree_survives_auto_gc_during_start(self):
        for i, match in enumerate((("worktree", "add"), ("submodule", "update"))):
            with self.subTest(after=match), self.around_git(match, after=self.ag.auto_gc), \
                    mock.patch.object(self.ag, "UNOWNED_GRACE_MIN", 0):
                slug = f"nova-{i}"
                self.run_agents("start", "claude", slug, "-m", f"tarefa {i}", "--force")
                self.assertTrue((self.trees / slug / "a.txt").exists())
                t = self.state()["tasks"][slug]
                self.assertEqual((t["status"], t["branch"]), ("active", f"agent/claude/{slug}"))
                self.assertNotIn("creating", t)

    def test_manual_gc_does_not_release_task_being_created(self):
        gc = lambda: self.run_agents("gc", "--apply", "--idle", "0")
        with self.around_git(("worktree", "add"), before=gc, after=gc):
            self.run_agents("start", "claude", "nova", "--claim", "a.txt")
        st = self.state()
        self.assertEqual(st["tasks"]["nova"]["status"], "active")
        self.assertEqual(st["claims"]["a.txt"]["task"], "nova")
        self.assertTrue((self.trees / "nova" / "a.txt").exists())

    def test_task_without_registered_folder_owns_its_future_one(self):
        """`start` de uma cópia antiga do script, que só registra a pasta no fim."""
        self.run_agents("start", "claude", "antiga")
        self.edit_task("antiga", branch="", worktree="")
        with mock.patch.object(self.ag, "UNOWNED_GRACE_MIN", 0):
            self.ag.auto_gc()
        self.assertTrue((self.trees / "antiga").is_dir())

    def test_failed_add_is_undone_and_keeps_existing_folder(self):
        mine = self.trees / "nova"
        mine.mkdir(parents=True)
        (mine / "b.txt").write_text("b\n")
        with self.assertRaises(SystemExit):
            self.run_agents("start", "claude", "nova", "--claim", "a.txt")
        st = self.state()
        self.assertEqual((st["tasks"], st["claims"], st["queue"]), ({}, {}, []))
        self.assertTrue((mine / "b.txt").exists())
        self.assertEqual(self.sh("git", "branch", "--list", "agent/*"), "")

    def test_failed_submodules_are_undone_and_start_can_be_repeated(self):
        def fail():
            raise SystemExit(1)
        with self.around_git(("submodule", "update"), before=fail), self.assertRaises(SystemExit):
            self.run_agents("start", "claude", "nova", "--claim", "a.txt")
        self.assertFalse((self.trees / "nova").exists())
        self.assertEqual(self.state()["tasks"], {})
        self.run_agents("start", "claude", "nova", "--claim", "a.txt")
        self.assertTrue((self.trees / "nova").is_dir())

    # ---- plano velho

    def test_stale_plan_does_not_remove_folder_that_gained_an_owner(self):
        self.run_agents("start", "claude", "nova")
        wt = self.trees / "nova"
        self.ag.apply_gc([("remove", None, wt, "plano velho")], verbose=False)
        self.ag.apply_gc([("remove", "nova", wt, "plano velho")], verbose=False)
        self.assertTrue(wt.is_dir())
        self.assertEqual(self.state()["tasks"]["nova"]["status"], "active")

    # ---- commits de submódulo que o superprojeto não aponta

    def test_gc_keeps_unlinked_submodule_commits(self):
        self.add_submodule()
        self.start_done("feita")
        wt = self.trees / "feita"
        self.commit(wt / "sub", "novo.txt")
        self.assertEqual(self.ag.changed_files(wt), [], "o worktree parece limpo")
        unowned = self.add_unowned("solta", 0)
        self.sh("git", "submodule", "update", "-q", "--init", cwd=unowned)
        self.commit(unowned / "sub", "novo.txt")
        self.assertEqual(self.gc_plan().count(("keep", "feita")), 1)
        self.assertEqual(self.gc_plan().count(("keep", None)), 1)
        out = self.run_agents("gc", "--apply", "--idle", "0")
        self.assertIn("commits em submódulo", out)
        with mock.patch.object(self.ag, "UNOWNED_GRACE_MIN", 0):
            self.ag.auto_gc()
        self.assertTrue((wt / "sub" / "novo.txt").exists())
        self.assertTrue((unowned / "sub" / "novo.txt").exists())

    def test_gc_keeps_submodule_commits_left_in_a_branch(self):
        self.add_submodule()
        self.start_done("feita")
        sub = self.trees / "feita" / "sub"
        before = self.sh("git", "rev-parse", "HEAD", cwd=sub)
        self.sh("git", "checkout", "-q", "-b", "rascunho", cwd=sub)
        self.commit(sub, "novo.txt")
        self.sh("git", "checkout", "-q", "--detach", before, cwd=sub)
        self.assertIn(("keep", "feita"), self.gc_plan())

    def test_stale_plan_does_not_remove_new_submodule_commits(self):
        self.add_submodule()
        self.start_done("feita")
        wt = self.trees / "feita"
        self.commit(wt / "sub", "novo.txt")
        self.ag.apply_gc([("remove", "feita", wt, "plano velho")], verbose=False)
        self.assertTrue((wt / "sub" / "novo.txt").exists())

    def test_finish_no_merge_remove_refuses_unlinked_submodule_commits(self):
        self.add_submodule()
        self.run_agents("start", "claude", "nova", "--claim", "a.txt")
        wt = self.trees / "nova"
        self.commit(wt / "sub", "novo.txt")
        with self.assertRaises(SystemExit):
            self.run_agents("finish", "nova", "--no-merge", "--remove")
        self.assertTrue((wt / "sub" / "novo.txt").exists())
        st = self.state()
        self.assertEqual((st["tasks"]["nova"]["status"], list(st["claims"])), ("active", ["a.txt"]))
        self.run_agents("finish", "nova", "--no-merge", "--remove", "--force")
        self.assertFalse(wt.exists())

    def test_pointer_alone_does_not_save_submodule_commits(self):
        """O ponteiro commitado na branch não guarda o commit, que só está neste clone."""
        self.add_submodule()
        self.run_agents("start", "claude", "nova")
        wt = self.trees / "nova"
        self.commit(wt / "sub", "novo.txt")
        self.sh("git", "commit", "-q", "-am", "ponteiro", cwd=wt)
        with self.assertRaises(SystemExit):
            self.run_agents("finish", "nova", "--no-merge", "--remove")
        self.assertTrue((wt / "sub" / "novo.txt").exists())
        # Nem a branch de outra tarefa que contém o ponteiro, se o clone dela não tem o commit.
        self.run_agents("start", "claude", "segue")
        self.sh("git", "merge", "-q", "--ff-only", "agent/claude/nova", cwd=self.trees / "segue")
        self.edit_task("nova", status="done")
        self.assertIn(("keep", "nova"), self.gc_plan())
        # Com o commit no outro worktree, este pode sair.
        self.sh("git", "fetch", "-q", str(wt / "sub"), "HEAD", cwd=self.trees / "segue" / "sub")
        self.run_agents("gc", "--apply", "--idle", "0")
        self.assertFalse(wt.exists())

    def test_finish_refuses_to_merge_unlinked_submodule_commits(self):
        self.add_submodule()
        self.run_agents("start", "claude", "nova")
        wt = self.trees / "nova"
        self.commit(wt / "sub", "novo.txt")
        with self.assertRaises(SystemExit):
            self.run_agents("finish", "nova", "--no-push", "--no-test")
        self.assertTrue((wt / "sub" / "novo.txt").exists())
        self.assertEqual(self.state()["tasks"]["nova"]["status"], "active")

    # ---- submódulos trazidos por merge

    def start_with_submodule_commit(self, slug):
        """Tarefa com um commit no submódulo e o ponteiro commitado, sem publicar."""
        self.run_agents("start", "claude", slug)
        wt = self.trees / slug
        self.commit(wt / "sub", "novo.txt")
        self.sh("git", "commit", "-q", "-am", "ponteiro", cwd=wt)
        return wt

    def point_to_missing_commit(self, repo):
        """Commita em repo um ponteiro para um commit que não existe em lugar nenhum."""
        self.sh("git", "update-index", "--cacheinfo", f"160000,{'1' * 40},sub", cwd=repo)
        self.sh("git", "commit", "-q", "-m", "ponteiro perdido", cwd=repo)

    def test_start_from_task_brings_its_unpublished_submodule_commits(self):
        self.add_submodule()
        self.start_with_submodule_commit("nova")
        out = self.run_agents("start", "claude", "segue", "--base", "agent/claude/nova")
        wt = self.trees / "segue"
        self.assertTrue((wt / "sub" / "novo.txt").exists())
        self.assertEqual(self.ag.unlinked_submodules(wt), [])
        self.assertNotIn("aviso", out)

    def test_start_from_task_merges_submodule_commits_of_both(self):
        """Os dois lados mudaram o submódulo: o merge dentro dele precisa do commit do outro."""
        self.add_submodule()
        self.start_with_submodule_commit("nova")
        self.run_agents("start", "claude", "segue")
        wt = self.trees / "segue"
        self.commit(wt / "sub", "meu.txt")
        self.sh("git", "commit", "-q", "-am", "meu ponteiro", cwd=wt)
        self.ag.sync_with_base(wt, "agent/claude/nova")
        self.assertTrue((wt / "sub" / "novo.txt").exists())
        self.assertTrue((wt / "sub" / "meu.txt").exists())
        self.assertEqual(self.ag.unlinked_submodules(wt), [])

    def test_start_warns_when_submodule_commit_is_nowhere(self):
        self.add_submodule()
        self.run_agents("start", "claude", "nova")
        self.point_to_missing_commit(self.trees / "nova")
        out = self.run_agents("start", "claude", "segue", "--base", "agent/claude/nova")
        self.assertIn("aviso: sub: não achei o commit 111111111111", out)

    def test_failed_submodule_checkout_is_reported(self):
        self.add_submodule()
        self.start_with_submodule_commit("nova")
        self.run_agents("start", "claude", "segue")
        wt = self.trees / "segue"
        gitdir = Path(self.sh("git", "rev-parse", "--absolute-git-dir", cwd=wt / "sub"))
        (gitdir / "index.lock").touch()
        self.assertIn("aviso: sub: não consegui levar o checkout", self.ag.sync_with_base(wt, "agent/claude/nova"))

    def test_finish_stops_when_submodule_commit_is_nowhere(self):
        self.add_submodule()
        self.run_agents("start", "claude", "nova")
        wt = self.trees / "nova"
        self.commit(wt, "c.txt")
        self.point_to_missing_commit(self.root)
        main = self.sh("git", "rev-parse", "main")
        with self.assertRaises(SystemExit):
            self.run_agents("finish", "nova", "--no-push", "--no-test")
        self.assertEqual(self.sh("git", "rev-parse", "main"), main)
        self.assertEqual(self.state()["tasks"]["nova"]["status"], "active")

    def test_submodule_removed_by_the_base_is_not_reported(self):
        self.add_submodule()
        self.run_agents("start", "claude", "nova")
        wt = self.trees / "nova"
        self.commit(wt, "c.txt")
        self.sh("git", "rm", "-q", "sub")
        self.sh("git", "commit", "-q", "-m", "sem sub")
        self.assertNotIn("aviso", self.ag.sync_with_base(wt, "main"))
        self.assertTrue((wt / "sub" / ".git").exists())

    # ---- o que continua sendo limpo

    def test_linked_submodule_commits_are_cleaned_after_merge(self):
        self.add_submodule()
        self.run_agents("start", "claude", "feita")
        wt = self.trees / "feita"
        self.commit(wt / "sub", "novo.txt")
        self.sh("git", "add", "sub", cwd=wt)
        self.sh("git", "commit", "-q", "-m", "ponteiro", cwd=wt)
        with mock.patch.object(self.ag, "auto_gc"):
            self.run_agents("finish", "feita", "--no-push", "--no-test", "--keep")
        self.assertIn(("remove", "feita"), self.gc_plan())
        self.run_agents("gc", "--apply", "--idle", "0")
        self.assertFalse(wt.exists())
        self.assertTrue((self.root / "sub" / "novo.txt").exists())

    def test_submodule_only_behind_the_pointer_is_cleaned(self):
        """`git merge main` à mão avança o ponteiro e deixa o checkout no commit antigo."""
        origin = self.add_submodule()
        self.start_done("feita")
        wt = self.trees / "feita"
        self.commit(origin, "novo.txt")
        self.sh("git", "pull", "-q", "origin", "main", cwd=self.root / "sub")
        self.sh("git", "commit", "-q", "-am", "avança sub")
        self.sh("git", "merge", "-q", "--ff-only", "main", cwd=wt)
        self.assertEqual(self.ag.unlinked_submodules(wt), ["sub"])
        self.run_agents("gc", "--apply", "--idle", "0")
        self.assertFalse(wt.exists())

    def test_done_and_integrated_worktree_is_removed(self):
        self.run_agents("start", "claude", "feita")
        wt = self.trees / "feita"
        (wt / "c.txt").write_text("c\n")
        self.sh("git", "add", ".", cwd=wt)
        self.sh("git", "commit", "-q", "-m", "c", cwd=wt)
        self.edit_task("feita", status="done")
        self.ag.auto_gc()
        self.assertTrue(wt.is_dir(), "ainda não integrada")
        self.sh("git", "merge", "-q", "--ff-only", "agent/claude/feita")
        with contextlib.redirect_stdout(io.StringIO()):
            self.ag.auto_gc()
        self.assertFalse(wt.exists())
        self.assertTrue(self.state()["tasks"]["feita"]["merged"])

    def test_finish_merges_and_removes_worktree(self):
        self.run_agents("start", "claude", "feita")
        wt = self.trees / "feita"
        (wt / "c.txt").write_text("c\n")
        self.sh("git", "add", ".", cwd=wt)
        self.sh("git", "commit", "-q", "-m", "c", cwd=wt)
        self.run_agents("finish", "feita", "--no-push", "--no-test")
        self.assertFalse(wt.exists())
        self.assertTrue((self.root / "c.txt").exists())

    def test_finish_from_inside_worktree_is_refused_on_windows(self):
        """No Windows a pasta não sai enquanto é o cwd do shell/sessão: recusa antes do merge."""
        if os.name != "nt":
            self.skipTest("only Windows keeps the worktree locked by the current directory")
        self.run_agents("start", "claude", "nova")
        wt = self.trees / "nova"
        before = self.sh("git", "rev-parse", "main")
        os.chdir(wt)
        try:
            with self.assertRaises(SystemExit) as cm:
                self.run_agents("finish", "nova", "--no-test", "--no-push")
        finally:
            os.chdir(self.root)
        self.assertEqual(cm.exception.code, 1)
        self.assertEqual(self.sh("git", "rev-parse", "main"), before)
        self.assertEqual(self.state()["tasks"]["nova"]["status"], "active")
        self.assertTrue(wt.is_dir())

    def test_finish_tests_leaving_dirty_worktree_do_not_publish_merge(self):
        self.run_agents("start", "claude", "nova", "--claim", "a.txt")
        wt = self.trees / "nova"
        (wt / "c.txt").write_text("c\n")
        self.sh("git", "add", "c.txt", cwd=wt)
        self.sh("git", "commit", "-q", "-m", "c", cwd=wt)
        before = self.sh("git", "rev-parse", "main")
        with self.assertRaises(SystemExit):
            self.run_agents("finish", "nova", "--no-push", "--test-cmd", "echo x>gerado.tmp")
        self.assertEqual(self.sh("git", "rev-parse", "main"), before)
        self.assertFalse((self.root / "c.txt").exists())
        self.assertTrue((wt / "gerado.tmp").exists())
        st = self.state()
        self.assertEqual(st["tasks"]["nova"]["status"], "active")
        self.assertEqual(st["claims"]["a.txt"]["task"], "nova")

    def test_finish_releases_task_and_keeps_dirty_worktree_after_published_merge(self):
        self.run_agents("start", "claude", "nova", "--claim", "a.txt")
        wt = self.trees / "nova"
        (wt / "c.txt").write_text("c\n")
        self.sh("git", "add", "c.txt", cwd=wt)
        self.sh("git", "commit", "-q", "-m", "c", cwd=wt)
        self.run_agents("start", "claude", "outra", "--claim", "a.txt", "--queue")
        self.assertEqual([q["task"] for q in self.state()["queue"]], ["outra"])
        real_merge = self.ag.merge_task

        def merge_then_dirty(t, a):
            result = real_merge(t, a)
            (wt / "gerado.tmp").write_text("artefato\n")
            return result

        with mock.patch.object(self.ag, "merge_task", merge_then_dirty):
            out = self.run_agents("finish", "nova", "--no-push", "--no-test")
        self.assertTrue((self.root / "c.txt").exists())
        self.assertTrue((wt / "gerado.tmp").exists())
        self.assertEqual((wt / "gerado.tmp").read_text(), "artefato\n")
        st = self.state()
        self.assertEqual(st["tasks"]["nova"]["status"], "done")
        self.assertTrue(st["tasks"]["nova"]["merged"])
        self.assertEqual(st["claims"]["a.txt"]["task"], "outra")
        self.assertTrue(st["claims"]["a.txt"].get("from_queue"))
        self.assertEqual(st["queue"], [])
        self.assertIn("Merge feito em main", out)
        self.assertNotIn("Worktree removido", out)
        self.assertIn("gerado.tmp", out)
        self.assertIn("alteração(ões) não commitada(s)", out)

    # ---- testes que o finish roda

    def start_with_project(self, change, *, package=False, src_tauri=False, root_cargo=False):
        """Tarefa que muda o arquivo `change` num repo com os arquivos de build pedidos."""
        if package:
            (self.root / "package.json").write_text('{"scripts": {"build": "vite build"}}\n')
        if src_tauri:
            (self.root / "src-tauri" / "src").mkdir(parents=True)
            (self.root / "src-tauri" / "Cargo.toml").write_text('[package]\nname = "app"\n')
            (self.root / "src-tauri" / "src" / "lib.rs").write_text("")
        if root_cargo:
            (self.root / "Cargo.toml").write_text('[package]\nname = "app"\n')
        self.sh("git", "add", ".")
        self.sh("git", "commit", "-q", "-m", "projeto")
        self.run_agents("start", "claude", "nova")
        wt = self.trees / "nova"
        with open(wt / change, "a") as f:
            f.write("// mudou\n" if change.endswith(".rs") else "x\n")
        self.sh("git", "add", ".", cwd=wt)
        self.sh("git", "commit", "-q", "-m", "muda", cwd=wt)
        return wt

    def finish_recording_tests(self, *options, fail=None):
        """Roda o finish sem executar os testes; devolve os comandos de teste pedidos."""
        ran, real = [], self.ag.run

        def fake(cmd, *args, **kw):
            if not kw.get("shell"):
                return real(cmd, *args, **kw)
            ran.append(cmd)
            return subprocess.CompletedProcess(cmd, int(bool(fail and fail in cmd)))
        with mock.patch.object(self.ag, "run", fake):
            if fail:
                with self.assertRaises(SystemExit):
                    self.run_agents("finish", "nova", "--no-push", *options)
            else:
                self.run_agents("finish", "nova", "--no-push", *options)
        return ran

    def test_finish_runs_frontend_build_and_rust_tests_when_both_exist(self):
        self.start_with_project("a.txt", package=True, src_tauri=True)
        self.assertEqual(self.finish_recording_tests(),
                         ["npm run build", "cargo test --manifest-path src-tauri/Cargo.toml"])

    def test_finish_runs_only_rust_tests_after_node_is_gone(self):
        self.start_with_project("a.txt", src_tauri=True)
        self.assertEqual(self.finish_recording_tests(), ["cargo test --manifest-path src-tauri/Cargo.toml"])

    def test_finish_runs_root_cargo_tests_when_manifest_is_at_the_root(self):
        self.start_with_project("a.txt", root_cargo=True)
        self.assertEqual(self.finish_recording_tests(), ["cargo test"])

    def test_finish_runs_only_the_test_command_asked_for(self):
        self.start_with_project("a.txt", package=True, src_tauri=True)
        self.assertEqual(self.finish_recording_tests("--test-cmd", "true"), ["true"])

    def test_failed_tests_stop_the_merge(self):
        wt = self.start_with_project("a.txt", src_tauri=True)
        before = self.sh("git", "rev-parse", "main")
        self.finish_recording_tests(fail="cargo test")
        self.assertEqual(self.sh("git", "rev-parse", "main"), before)
        self.assertTrue(wt.is_dir())
        self.assertEqual(self.state()["tasks"]["nova"]["status"], "active")

    def test_unowned_worktree_is_removed_only_when_old(self):
        self.old_commits(self.ag.UNOWNED_GRACE_MIN + 60)
        recent = self.add_unowned("recente", 5)
        old = self.add_unowned("velho", self.ag.UNOWNED_GRACE_MIN + 60)
        with contextlib.redirect_stdout(io.StringIO()):
            self.ag.auto_gc()
        self.assertTrue(recent.is_dir())
        self.assertFalse(old.exists())

    def test_release_still_frees_task_whose_folder_vanished(self):
        self.run_agents("start", "claude", "sumida", "--claim", "a.txt")
        self.sh("git", "worktree", "remove", "--force", str(self.trees / "sumida"))
        self.run_agents("gc", "--apply")
        st = self.state()
        self.assertEqual(st["tasks"]["sumida"]["status"], "abandoned")
        self.assertEqual(st["claims"], {})

    # ---- tarefa que ainda não tem worktree (start --wait na fila)

    def while_waiting(self, *steps):
        """Cada passo roda no lugar de um `sleep` da espera; um a mais é espera sem fim."""
        pending = list(steps)

        def sleep(_):
            if not pending:
                raise AssertionError("continuou esperando")
            pending.pop(0)()
        return mock.patch.object(self.ag.time, "sleep", sleep)

    def release(self, slug, *paths):
        return lambda: self.run_agents("release", "--task", slug, *paths)

    def start_waiting(self, slug, *claims):
        """Deixa a tarefa como um `start --wait` interrompido: ativa, na fila, sem worktree."""
        with self.assertRaises(SystemExit), self.while_waiting(lambda: None):
            self.run_agents("start", "claude", slug, "--claim", *claims, "--wait", "--timeout", "0.000001")
        self.assertEqual(self.state()["tasks"][slug]["worktree"], "")

    def test_finish_remove_without_worktree_releases_and_removes_nothing(self):
        self.run_agents("start", "claude", "dona", "--claim", "a.txt")
        for flags in (["--remove"], ["--remove", "--force"], []):
            with self.subTest(flags=flags):
                self.start_waiting("espera", "a.txt", "livre.txt")
                (self.root / "solto.txt").write_text("x\n")
                called = []
                with self.around_git(("worktree", "remove"), before=lambda: called.append(1)):
                    out = self.run_agents("finish", "espera", "--no-merge", *flags)
                self.assertEqual(called, [])
                self.assertNotIn("Worktree removido", out)
                st = self.state()
                self.assertEqual(st["tasks"]["espera"]["status"], "done")
                self.assertEqual({p: c["task"] for p, c in st["claims"].items()}, {"a.txt": "dona"})
                self.assertEqual(st["queue"], [])
                self.assertTrue((self.root / "solto.txt").exists())

    def test_finish_with_merge_without_worktree_is_refused(self):
        self.run_agents("start", "claude", "dona", "--claim", "a.txt")
        self.start_waiting("espera", "a.txt")
        with self.assertRaises(SystemExit), mock.patch.object(self.ag, "die", side_effect=SystemExit) as die:
            self.run_agents("finish", "espera", "--no-push", "--no-test")
        self.assertIn("ainda não tem worktree", die.call_args[0][0])
        self.assertEqual(self.state()["tasks"]["espera"]["status"], "active")

    def test_status_does_not_count_current_folder_for_task_without_worktree(self):
        self.run_agents("start", "claude", "dona", "--claim", "a.txt")
        self.start_waiting("espera", "a.txt")
        self.run_agents("finish", "dona", "--no-merge", "--remove")
        (self.root / "solto.txt").write_text("x\n")
        out = self.run_agents("status")
        self.assertIn("ainda sem worktree", out)
        self.assertNotIn("alterados:", out)

    def test_status_slow_prediction_does_not_block_state_operation(self):
        self.run_agents("start", "claude", "dona", "--claim", "a.txt")
        self.run_agents("start", "codex", "espera")
        entered, unblock = threading.Event(), threading.Event()
        real_predict = self.ag.predict_conflicts

        def slow_predict(wt, ref):
            entered.set()
            self.assertTrue(unblock.wait(10), "status não chegou a prever conflitos")
            return real_predict(wt, ref)

        result = {}

        def status():
            out = io.StringIO()
            try:
                with mock.patch.object(self.ag, "predict_conflicts", slow_predict), \
                        mock.patch.object(sys, "argv", ["agents", "status"]), \
                        contextlib.redirect_stdout(out), contextlib.redirect_stderr(out):
                    self.ag.main()
                result["out"] = out.getvalue()
            except BaseException as exc:
                result["error"] = exc

        thread = threading.Thread(target=status)
        thread.start()
        try:
            self.assertTrue(entered.wait(10), "status não entrou na previsão lenta")
            # Com o status parado no git lento, uma escrita no estado tem de passar.
            r = subprocess.run([sys.executable, str(SCRIPT), "claim", "--task", "espera", "b.txt"],
                               cwd=self.root, text=True, capture_output=True, timeout=5)
            self.assertEqual((r.returncode, r.stdout.strip()), (0, "reservado."), r.stderr)
            self.assertEqual(self.state()["claims"]["b.txt"]["task"], "espera")
        finally:
            unblock.set()
            thread.join(10)
        self.assertFalse(thread.is_alive())
        if "error" in result:
            raise result["error"]
        out = result["out"]
        self.assertIn("● dona", out)
        self.assertIn("● espera", out)
        # O quadro saiu do snapshot inicial, anterior à reserva feita no meio.
        self.assertNotIn("b.txt", out)

    def test_start_wait_stops_waiting_for_released_file(self):
        self.run_agents("start", "claude", "dona", "--claim", "a.txt")
        with self.while_waiting(self.release("espera", "a.txt")):
            out = self.run_agents("start", "claude", "espera", "--claim", "a.txt", "livre.txt", "--wait")
        self.assertIn("não espero mais (solto com release): a.txt", out)
        self.assertTrue((self.trees / "espera").is_dir())
        self.assertEqual({p: c["task"] for p, c in self.state()["claims"].items()},
                         {"a.txt": "dona", "livre.txt": "espera"})

    def test_wait_continues_for_the_files_not_released(self):
        self.run_agents("start", "claude", "dona", "--claim", "a.txt", "b.txt")
        self.run_agents("start", "claude", "espera")
        with self.while_waiting(self.release("espera", "a.txt"), self.release("dona", "b.txt")):
            out = self.run_agents("wait", "--task", "espera", "a.txt", "b.txt")
        self.assertIn("LIBERADO para a tarefa 'espera': b.txt.", out)
        self.assertEqual({p: c["task"] for p, c in self.state()["claims"].items()},
                         {"a.txt": "dona", "b.txt": "espera"})

    def test_wait_fails_when_everything_was_released(self):
        self.run_agents("start", "claude", "dona", "--claim", "a.txt")
        self.run_agents("start", "claude", "espera")
        with self.while_waiting(self.release("espera")), self.assertRaises(SystemExit) as end:
            self.run_agents("wait", "--task", "espera", "a.txt")
        self.assertEqual(end.exception.code, 5)

    # ---- empréstimo de um arquivo reservado

    def owners(self):
        return {p: c["task"] for p, c in self.state()["claims"].items()}

    def write_commit(self, slug, text, name="a.txt"):
        (self.trees / slug / name).write_text(text)
        self.sh("git", "commit", "-qam", f"{slug} muda {name}", cwd=self.trees / slug)

    def two_tasks(self, claim="a.txt"):
        (self.root / "a.txt").write_text("".join(f"{i}\n" for i in range(20)))
        self.sh("git", "commit", "-qam", "linhas")
        self.run_agents("start", "claude", "dona", "--claim", claim)
        self.run_agents("start", "codex", "pequena")

    def lines(self, **changes):
        return "".join(f"{changes.get(f'l{i}', i)}\n" for i in range(20))

    def finish(self, slug):
        return self.run_agents("finish", slug, "--no-push", "--no-test")

    def fails(self, *argv):
        with self.assertRaises(SystemExit), mock.patch.object(self.ag, "die", side_effect=SystemExit) as die:
            self.run_agents(*argv)
        return die.call_args[0][0]

    def test_untouched_file_is_lent_at_once_and_comes_back(self):
        self.two_tasks()
        self.run_agents("start", "claude", "terceira")
        self.run_agents("claim", "--queue", "--task", "terceira", "a.txt")
        self.run_agents("borrow", "--task", "pequena", "a.txt", "-m", "linha 2")
        self.assertEqual(self.owners(), {"a.txt": "pequena"})
        self.assertIn("foi emprestado", self.run_agents("claim", "--task", "dona", "outro.txt"))
        self.write_commit("pequena", self.lines(l2="dois"))
        self.finish("pequena")
        # Volta ao dono, não a quem estava na fila.
        self.assertEqual(self.owners()["a.txt"], "dona")
        out = self.run_agents("wait", "--task", "dona", "a.txt")
        self.assertIn("voltou para você", out)
        self.assertIn("dois", (self.trees / "dona" / "a.txt").read_text())
        self.finish("dona")
        self.assertEqual(self.owners()["a.txt"], "terceira")

    def test_touched_file_is_only_lent_by_its_owner(self):
        self.two_tasks()
        (self.trees / "dona" / "a.txt").write_text(self.lines(l15="quinze"))
        out = self.run_agents("borrow", "--task", "pequena", "a.txt", "-m", "linha 2")
        self.assertIn("pedido enviado", out)
        self.assertEqual(self.owners(), {"a.txt": "dona"})
        self.assertIn("pequena pede a.txt emprestado: linha 2", self.run_agents("status"))
        self.assertIn("não commitadas", self.fails("lend", "--task", "dona", "a.txt"))
        self.sh("git", "commit", "-qam", "parte da dona", cwd=self.trees / "dona")
        self.run_agents("lend", "--task", "dona", "a.txt")
        self.assertEqual(self.owners(), {"a.txt": "pequena"})
        self.assertEqual((self.state()["queue"], self.state()["requests"]), ([], []))
        self.write_commit("pequena", self.lines(l2="dois"))
        self.finish("pequena")
        self.run_agents("wait", "--task", "dona", "a.txt")
        self.finish("dona")
        self.assertEqual((self.root / "a.txt").read_text(), self.lines(l2="dois", l15="quinze"))

    def test_owner_cannot_commit_a_lent_file(self):
        self.two_tasks()
        self.run_agents("borrow", "--task", "pequena", "a.txt", "-m", "x")
        (self.trees / "dona" / "a.txt").write_text("outra\n")
        os.chdir(self.trees / "dona")
        self.assertIn("reservado por codex (tarefa pequena)", self.fails("check"))

    def test_file_inside_a_claimed_folder_is_lent(self):
        (self.root / "dir").mkdir()
        for n in ("x.txt", "y.txt"):
            (self.root / "dir" / n).write_text("1\n")
        self.sh("git", "add", ".")
        self.sh("git", "commit", "-qm", "pasta")
        self.two_tasks(claim="dir")
        self.run_agents("borrow", "--task", "pequena", "dir/x.txt", "-m", "x")
        self.assertEqual(self.owners(), {"dir": "dona", "dir/x.txt": "pequena"})
        self.assertIn("tarefa pequena", self.run_agents("who", "dir/x.txt"))
        self.assertIn("tarefa dona", self.run_agents("who", "dir/y.txt"))
        for slug, name, ok in (("pequena", "x.txt", True), ("pequena", "y.txt", False), ("dona", "x.txt", False)):
            with self.subTest(slug=slug, name=name):
                os.chdir(self.trees / slug)
                (self.trees / slug / "dir" / name).write_text("2\n")
                if ok:
                    self.assertIn("nenhum conflito", self.run_agents("check"))
                else:
                    self.assertIn("reservado por", self.fails("check"))
                self.sh("git", "checkout", "-q", "dir", cwd=self.trees / slug)
        self.write_commit("pequena", "2\n", "dir/x.txt")
        os.chdir(self.root)
        self.finish("pequena")
        self.run_agents("wait", "--task", "dona", "dir/x.txt")
        self.assertEqual(self.owners(), {"dir": "dona", "dir/x.txt": "dona"})
        self.run_agents("release", "--task", "dona", "dir")
        self.assertEqual(self.owners(), {})

    def test_lent_file_is_not_lent_again(self):
        self.two_tasks()
        self.run_agents("start", "claude", "terceira")
        self.run_agents("borrow", "--task", "pequena", "a.txt", "-m", "x")
        self.assertIn("já está emprestado", self.run_agents("borrow", "--task", "terceira", "a.txt", "-m", "y"))
        self.assertEqual(self.owners(), {"a.txt": "pequena"})
        self.assertIn("é emprestado da tarefa dona", self.fails("lend", "--task", "pequena", "a.txt", "--to", "terceira"))

    def test_borrower_stays_with_the_file_when_the_owner_ends(self):
        self.two_tasks()
        self.run_agents("borrow", "--task", "pequena", "a.txt", "-m", "x")
        self.run_agents("finish", "dona", "--no-merge", "--remove")
        self.assertEqual(self.owners(), {"a.txt": "pequena"})
        self.run_agents("release", "--task", "pequena", "a.txt")
        self.assertEqual(self.owners(), {})

    def test_loan_inside_a_submodule_joins_both_changes(self):
        origin = self.add_submodule()
        (origin / "s.txt").write_text(self.lines())
        self.sh("git", "commit", "-qam", "linhas", cwd=origin)
        self.sh("git", "pull", "-q", "origin", "main", cwd=self.root / "sub")
        self.sh("git", "commit", "-qam", "ponteiro")
        self.run_agents("start", "claude", "dona", "--claim", "sub/s.txt")
        self.run_agents("start", "codex", "pequena")

        def change(slug, text):
            (self.trees / slug / "sub" / "s.txt").write_text(text)
            self.sh("git", "commit", "-qam", slug, cwd=self.trees / slug / "sub")
            self.sh("git", "commit", "-qam", f"ponteiro {slug}", cwd=self.trees / slug)

        change("dona", self.lines(l15="quinze"))
        self.assertIn("pedido enviado", self.run_agents("borrow", "--task", "pequena", "sub/s.txt", "-m", "x"))
        self.run_agents("lend", "--task", "dona", "sub/s.txt")
        change("pequena", self.lines(l2="dois"))
        self.finish("pequena")
        both = self.lines(l2="dois", l15="quinze")
        self.run_agents("wait", "--task", "dona", "sub/s.txt")
        self.assertEqual((self.trees / "dona" / "sub" / "s.txt").read_text(), both)
        self.finish("dona")
        self.assertEqual((self.root / "sub" / "s.txt").read_text(), both)

    def test_recall_and_release_never_split_a_changed_file(self):
        self.two_tasks()
        self.run_agents("borrow", "--task", "pequena", "a.txt", "-m", "x")
        self.run_agents("recall", "--task", "dona", "a.txt")
        self.assertEqual(self.owners(), {"a.txt": "dona"})
        self.run_agents("borrow", "--task", "pequena", "a.txt", "-m", "x")
        self.write_commit("pequena", "mudou\n")
        self.assertIn("já alterou", self.fails("recall", "--task", "dona", "a.txt"))
        self.assertIn("ainda não publicou", self.fails("release", "--task", "pequena", "a.txt"))
        self.assertEqual(self.owners(), {"a.txt": "pequena"})

    def test_vanished_borrower_gives_the_file_back(self):
        self.two_tasks()
        self.run_agents("borrow", "--task", "pequena", "a.txt", "-m", "x")
        self.sh("git", "worktree", "remove", "--force", str(self.trees / "pequena"))
        self.run_agents("gc", "--apply")
        self.assertEqual(self.owners(), {"a.txt": "dona"})

    def test_edit_hook_delivers_the_notice_once(self):
        self.two_tasks(claim="livre.txt")
        self.run_agents("borrow", "--task", "pequena", "livre.txt", "-m", "x")
        event = json.dumps({"tool_input": {"file_path": str(self.trees / "dona" / "a.txt")}})
        for blocked in (True, False):
            err = io.StringIO()
            with mock.patch.object(sys, "argv", ["agents", "hook-pretool"]), \
                    mock.patch.object(sys, "stdin", io.StringIO(event)), contextlib.redirect_stderr(err):
                if blocked:
                    with self.assertRaises(SystemExit) as end:
                        self.ag.main()
                    self.assertEqual(end.exception.code, 2)
                    self.assertIn("livre.txt foi emprestado", err.getvalue())
                else:
                    self.ag.main()
                    self.assertEqual(err.getvalue(), "")
        self.assertEqual(self.owners()["a.txt"], "dona")


if __name__ == "__main__":
    unittest.main()
