import unittest

from structural_navigation import Definition, verify_definition


def packet(path, *spans):
    return {"file": path, "symbols": [
        {"name": name, "kind": "function", "range": {"start_line": start, "end_line": end}}
        for name, start, end in spans
    ]}


class StructuralNavigationTests(unittest.TestCase):
    def test_fragment_identifies_the_method_called_by_the_proposed_wrapper(self):
        path = "choices.py"
        source = """class Choice:
    def normalize(self, value):
        return value.casefold() if self.ignore_case else value

    def convert(self, value):
        return self.normalize(value)
"""
        result = verify_definition(path, "Choice.convert", (3, 3), "Find casefold for ignore case",
                                   read_file=lambda _: source,
                                   lookup=lambda _: packet(path, ("normalize", 2, 3), ("convert", 5, 6)),
                                   import_targets=lambda _: ())
        self.assertEqual(result.definition, Definition(path, "Choice.normalize", 2))
        self.assertEqual(result.reason, "direct_delegation")

    def test_wrapper_with_own_behavior_and_lexical_match_are_preserved(self):
        path = "choices.py"
        source = """class Choice:
    def normalize(self, value):
        return value.casefold() if self.ignore_case else value

    def convert(self, value):
        normalized = self.normalize(value)
        return self.choices[normalized]
"""
        for proposal in ("Choice.convert", "unknown"):
            result = verify_definition(path, proposal, (3, 3), "Find casefold for ignore case",
                                       read_file=lambda _: source,
                                       lookup=lambda _: self.fail("unproven proposals should skip symbols"),
                                       import_targets=lambda _: ())
            self.assertIsNone(result.definition)

    def test_fragment_points_to_wrapper_so_the_wrapper_is_preserved(self):
        path = "testing.py"
        source = """class Echo:
    def read_one(self, count):
        return self.echo(self.stream.read1(count))

    def echo(self, data):
        return data
"""
        result = verify_definition(path, "Echo.read_one", (2, 3), "Read one chunk from a stream",
                                   read_file=lambda _: source,
                                   lookup=lambda _: self.fail("wrapper evidence should skip symbols"),
                                   import_targets=lambda _: ())
        self.assertIsNone(result.definition)

    def test_reexport_requires_a_unique_indexed_import_target(self):
        path, target = "src/symbols.rs", "src/symbols/vue.rs"
        source = "mod vue;\npub(crate) use vue::template_class_at;\nfn other() {}"
        files = {path: source, target: "\n" * 19 + "pub(crate) fn template_class_at() {}"}
        packets = {path: packet(path, ("other", 3, 3)),
                   target: packet(target, ("template_class_at", 20, 33))}
        result = verify_definition(path, "template_class_at", (2, 2), "Find template class",
                                   read_file=files.__getitem__, lookup=packets.__getitem__,
                                   import_targets=lambda _: (target,))
        self.assertEqual(result.definition, Definition(target, "template_class_at", 20))
        unresolved = verify_definition(path, "template_class_at", (2, 2), "Find template class",
                                       read_file=files.__getitem__, lookup=packets.__getitem__,
                                       import_targets=lambda _: (target, "src/symbols/vue/mod.rs"))
        self.assertIsNone(unresolved.definition)

    def test_python_reexport_rejects_rebinding(self):
        path, target = "src/click/__init__.py", "src/click/helpers.py"
        files = {path: "from .helpers import format_text as format_text\n",
                 target: "def format_text(value):\n    return value"}
        arguments = {"read_file": files.__getitem__, "lookup": lambda _: packet(target, ("format_text", 1, 2)),
                     "import_targets": lambda _: (target,)}
        result = verify_definition(path, "click.format_text", (1, 1), "Find formatted text", **arguments)
        self.assertEqual(result.definition, Definition(target, "format_text", 1))
        files[path] += "format_text = other\n"
        result = verify_definition(path, "click.format_text", (1, 1), "Find formatted text", **arguments)
        self.assertIsNone(result.definition)


if __name__ == "__main__":
    unittest.main()
