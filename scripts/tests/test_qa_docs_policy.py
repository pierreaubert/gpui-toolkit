import os
import pathlib
import re
import tempfile
import unittest
from unittest import mock

import qa_docs_policy


_FR010_DOCS = (
    "README.md",
    "AGENTS.md",
    "TUTORIAL.md",
    "reviews/safety.md",
    "SPECS.md",
    "crates/gpui-design/README.md",
    "crates/gpui-design/AGENTS.md",
    "crates/gpui-design-tools/README.md",
    "crates/gpui-themes/AGENTS.md",
    "crates/gpui-d3rs/README.md",
    "crates/gpui-d3rs/AGENTS.md",
    "crates/gpui-px/README.md",
    "crates/gpui-px/AGENTS.md",
    "crates/gpui-ui-kit/README.md",
    "crates/gpui-ui-kit/AGENTS.md",
    "crates/gpui-ui-kit-macros/AGENTS.md",
)


class DocumentationPolicyTests(unittest.TestCase):
    def test_resolves_gpui_revision_when_block_uses_another_fork_revision(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            (root / "Cargo.lock").write_text('''
version = 4
[[package]]
name = "block"
version = "0.1.6"
source = "git+https://github.com/pierreaubert/sotf-3rdparties?rev=compat#1111111111111111111111111111111111111111"
[[package]]
name = "sotf-gpui-toolkit-gpui"
version = "0.2.3"
source = "git+https://github.com/pierreaubert/sotf-3rdparties#2222222222222222222222222222222222222222"
''')
            with mock.patch.object(qa_docs_policy, "ROOT", root):
                self.assertEqual(
                    qa_docs_policy._cargo_lock_third_parties_rev(),
                    "2222222222222222222222222222222222222222",
                )

    def test_repository_documentation_policy(self) -> None:
        self.assertEqual(qa_docs_policy.check(), [])

    def test_fr010_docs_relative_links_resolve(self) -> None:
        root = qa_docs_policy.ROOT
        fence_re = re.compile(r"```.*?```", re.DOTALL)
        code_re = re.compile(r"`[^`]+`")
        inline_re = re.compile(r"!?\[[^\]]*\]\(([^)]+)\)")
        ref_re = re.compile(r"^\s*\[[^\]]+\]:\s*(\S+)", re.MULTILINE)
        scheme_re = re.compile(r"^[a-zA-Z][a-zA-Z0-9+.-]*:")

        broken: list[str] = []
        for rel in _FR010_DOCS:
            doc_path = root / rel
            self.assertTrue(doc_path.is_file(), f"missing documented file: {rel}")
            cleaned = code_re.sub(
                "", fence_re.sub("", doc_path.read_text(encoding="utf-8"))
            )
            for raw_target in inline_re.findall(cleaned) + ref_re.findall(cleaned):
                target = raw_target.strip()
                if target.startswith("<") and target.endswith(">"):
                    target = target[1:-1]
                if " " in target and not target.startswith("#"):
                    target = target.split(" ", 1)[0]
                if not target or target.startswith("#") or scheme_re.match(target):
                    continue
                path_part = target.split("#", 1)[0]
                if not path_part:
                    continue
                resolved = (
                    (root / path_part.lstrip("/"))
                    if path_part.startswith("/")
                    else (doc_path.parent / path_part)
                )
                if not os.path.exists(resolved):
                    broken.append(
                        f"{rel}: ({raw_target}) -> {os.path.normpath(os.path.relpath(resolved, root))}"
                    )

        self.assertEqual(broken, [], "broken relative Markdown links:\n" + "\n".join(broken))


if __name__ == "__main__":
    unittest.main()
