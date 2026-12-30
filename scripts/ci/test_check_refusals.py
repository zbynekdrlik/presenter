"""The check that every refusal is Slovak finds one that is not, wherever it is said."""

import pathlib
import tempfile
import unittest

import check_refusals

ROUTE = "presenter-server/src/router/songs.rs"


class CheckRefusals(unittest.TestCase):
    def found(self, files, left_out=()):
        with tempfile.TemporaryDirectory() as folder:
            crates = pathlib.Path(folder)
            for name, text in files.items():
                path = crates / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text, encoding="utf-8")
            return check_refusals.problems(crates, dict.fromkeys(left_out, "why"))

    def test_the_server_itself_speaks_slovak(self):
        self.assertEqual(check_refusals.problems(check_refusals.CRATES), [])

    def test_an_english_sentence_is_found_where_it_is_said(self):
        for call in (
            'AppError::not_found("song not found")',
            'AppError::new(\n    StatusCode::CONFLICT,\n    "the song has changed",\n)',
            'AppError::unprocessable(format!("{count} is too many"))',
            'Refusal::unfit("name cannot be empty")',
            'RepositoryError::Conflict("unknown (song)")',
        ):
            with self.subTest(call):
                found = self.found({ROUTE: f"fn refuse() {{\n    {call}\n}}\n"})
                self.assertEqual(len(found), 1, found)
                self.assertTrue(found[0].startswith(ROUTE), found)

    def test_a_sentence_that_has_a_name_is_read_where_it_is_written(self):
        files = {
            "presenter-core/src/missing.rs": 'pub const SONG: &str = "song not found";\n',
            ROUTE: "fn refuse() {\n    AppError::not_found(missing::SONG)\n}\n",
        }
        self.assertEqual(self.found(files), [f"{ROUTE}:2: 'not' in 'song not found'"])

    def test_two_files_may_give_two_sentences_the_same_name(self):
        files = {
            ROUTE: 'const GONE: &str = "Pieseň už neexistuje";\nfn a() {\n    AppError::not_found(GONE)\n}\n',
            "presenter-study/src/places.rs": 'pub const GONE: &str = "the place is gone";\n',
        }
        self.assertEqual(self.found(files), [])
        files[ROUTE] = "fn a() {\n    AppError::not_found(GONE)\n}\n"
        self.assertEqual(self.found(files), [f"{ROUTE}:2: 'the' in 'the place is gone'"])

    def test_a_sentence_put_together_before_the_call_is_read_there(self):
        text = (
            "fn a() {\n"
            '    let words = format!("{name} is not there");\n'
            "    Refusal::new(Why::NotThere, words)\n"
            "}\n\n"
            "fn b() {\n"
            '    let words = match day {\n        Some(day) => format!("Do {day}"),\n        None => "only today".into(),\n    };\n'
            "    AppError::conflict(words)\n"
            "}\n"
        )
        self.assertEqual(
            self.found({ROUTE: text}),
            [f"{ROUTE}:2: 'is' in '{{name}} is not there'", f"{ROUTE}:9: 'only' in 'only today'"],
        )

    def test_a_sentence_without_one_slovak_word_is_found_too(self):
        said = 'fn a() {\n    AppError::conflict("%s")\n}\n'
        found = self.found({ROUTE: said % "android stage display changed meanwhile"})
        self.assertEqual(len(found), 1, found)
        for slovak in ("Kniha neexistuje", "Zadaj adresu OSC", "Tento hlas tu nie je", "AI odpovedala chybou {status}"):
            self.assertEqual(self.found({ROUTE: said % slovak}), [])

    def test_a_rule_is_read_only_when_a_route_passes_its_words_on(self):
        rule = 'pub enum HostError {\n    #[error("host cannot be empty")]\n    Empty,\n}\n'
        core = {"presenter-core/src/host.rs": rule}
        self.assertEqual(self.found(core), [])
        passed = {**core, ROUTE: "fn a() {\n    AppError::by_rule::<HostError>(err)\n}\n"}
        self.assertEqual(len(self.found(passed)), 1)
        whole = {**passed, "presenter-core/src/host.rs": '#[error("no host is set")]\npub struct HostError { at: u8 }\n'}
        self.assertEqual(len(self.found(whole)), 1)

    def test_a_rule_told_by_one_sentence_keeps_its_own_words_for_the_log(self):
        rule = (
            'pub enum RemoteError {\n    #[error("no answer within 10 s")]\n    Late,\n}\n\n'
            'impl RemoteError {\n    /// Said to a person.\n    pub const TOLD: &str = "%s";\n}\n'
        )
        route = "fn a() {\n    err.downcast_ref::<RemoteError>()\n}\n"
        remote = "presenter-scripture/src/nlt.rs"
        self.assertEqual(self.found({ROUTE: route, remote: rule % "Preklad je nedostupný"}), [])
        found = self.found({ROUTE: route, remote: rule % "the translation is off"})
        self.assertEqual(found, [f"{remote}:8: 'the' in 'the translation is off'"])

    def test_slovak_values_faults_and_tests_are_no_problem(self):
        text = (
            "fn a() {\n"
            '    AppError::not_found(format!("Pieseň {name} už neexistuje"));\n'
            '    AppError::fault(&anyhow!("the disk is full"));\n'
            '    AppError::not_understood(StatusCode::BAD_REQUEST, "the form has no file");\n'
            '    // AppError::not_found("song not found")\n'
            "}\n\n#[cfg(test)]\nmod tests {\n    fn b() {\n"
            '        AppError::not_found("song not found");\n    }\n}\n'
        )
        self.assertEqual(self.found({ROUTE: text}), [])

    def test_a_file_is_left_out_only_while_it_needs_it(self):
        text = 'fn a() {\n    AppError::not_found("source not active")\n}\n'
        self.assertEqual(self.found({ROUTE: text}, [ROUTE]), [])
        quiet = self.found({ROUTE: "fn a() {}\n"}, [ROUTE])
        self.assertEqual(quiet, [f"{ROUTE}: nothing to leave out here any more"])


if __name__ == "__main__":
    unittest.main()
