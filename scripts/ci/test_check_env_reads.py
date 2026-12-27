"""Unit tests for check_env_reads.py."""

import pathlib
import sys
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).parent))

from check_env_reads import problems, undocumented  # noqa: E402

# Every named exception in use, and the one reader.
ALLOWED = {
    "presenter-kit/src/env.rs": "std::env::vars_os().collect()",
    "presenter-server/src/main.rs": """
        if std::env::var_os("RUST_LOG").is_none() {
            std::env::set_var("RUST_LOG", "info");
        }
        let env = Env::of_process();
    """,
    "presenter-server/src/bin/ai_eval/main.rs": 'std::env::var("RUST_LOG"); Env::of_process()',
    "presenter-server/src/panic_policy.rs": "std::env::var(VAR).is_ok()",
    "presenter-server/src/recordings/text.rs": "std::env::var_os(RECORD).is_some()",
}


def with_file(path: str, text: str) -> list:
    return problems({**ALLOWED, path: text})


class EnvReadsTests(unittest.TestCase):
    def test_the_reader_and_the_named_exceptions_are_allowed(self):
        self.assertEqual(problems(ALLOWED), [])

    def test_every_way_to_read_or_change_the_environment_is_refused(self):
        for text in (
            'std::env::var("PRESENTER_X")',
            'env::var_os("PRESENTER_X")',
            'std::env::var(\n    "PRESENTER_X",\n)',
            "std::env::vars()",
            "std::env::vars_os()",
            'std::env::set_var("PRESENTER_X", "1")',
            'std::env::remove_var("PRESENTER_X")',
            "use std::env::var;",
            "use std::env::{self, var};",
            "use std::env::*;",
            "use std::env as process;",
            "let read = std::env::var;",
            "Env::of_process()",
        ):
            with self.subTest(text):
                self.assertEqual(len(with_file("ai/mod.rs", text)), 1)

    def test_the_line_is_named_also_after_a_comment(self):
        text = '\n\n// env::var is not for here\nfn f() {\n    env::var("X");\n}'
        self.assertEqual(
            with_file("ai/mod.rs", text),
            ['ai/mod.rs:5: `env::var("X"` reads the environment'],
        )

    def test_what_is_no_variable_is_allowed(self):
        for text in (
            "std::env::temp_dir()",
            "std::env::current_exe()",
            "std::env::args()",
            'env!("CARGO_PKG_VERSION")',
            "use std::env::{args, temp_dir};",
            "/// Never `std::env::set_var` in a test.",
            'Env::of(&[("PRESENTER_X", "1")])',
        ):
            with self.subTest(text):
                self.assertEqual(with_file("ai/mod.rs", text), [])

    def test_an_exception_is_for_its_file_and_its_variable_only(self):
        self.assertEqual(len(with_file("ai/mod.rs", 'std::env::var("RUST_LOG")')), 1)
        more = ALLOWED["presenter-server/src/main.rs"] + 'std::env::var("PRESENTER_PORT")'
        self.assertEqual(len(with_file("presenter-server/src/main.rs", more)), 1)

    def test_an_exception_that_is_not_used_is_named(self):
        self.assertEqual(
            with_file("presenter-server/src/panic_policy.rs", ""),
            ["presenter-server/src/panic_policy.rs: the exception for VAR is no longer used, remove it"],
        )


class DocumentedTests(unittest.TestCase):
    def test_a_variable_the_page_does_not_describe_is_named_once(self):
        files = {
            "ai/config.rs": 'env.text("PRESENTER_NEW"); env.text("PRESENTER_OLD")',
            "ai/tests.rs": 'Env::of(&[("PRESENTER_NEW", "1")])',
        }
        self.assertEqual(
            undocumented(files, "| `PRESENTER_OLD` | unset | known |"),
            ["ai/config.rs: PRESENTER_NEW is not described in docs/configuration.md"],
        )

    def test_a_longer_name_does_not_describe_a_shorter_one(self):
        files = {"osc.rs": 'env.text("PRESENTER_OSC")'}
        self.assertEqual(len(undocumented(files, "`PRESENTER_OSC_PORT`")), 1)

    def test_comments_and_what_is_no_setting_need_no_description(self):
        files = {
            "router.rs": 'option_env!("PRESENTER_BUILD_CHANNEL")',
            "ndi.rs": '// "PRESENTER_GONE" was read here',
        }
        self.assertEqual(undocumented(files, ""), [])


if __name__ == "__main__":
    unittest.main()
