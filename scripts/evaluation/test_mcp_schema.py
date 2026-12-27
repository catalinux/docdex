"""Offline T54 contracts. Witnesses are schema inputs, never executed tool calls."""
from copy import deepcopy
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from mcp_schema import accepts, compare


def catalog(properties, required=()):
    schema = dict(type="object", properties=properties, required=list(required))
    return dict(profile="legacy", protocolVersion="2025-03-26", capabilities={},
                tools=[dict(name="lookup", inputSchema=schema)])


class SchemaTests(unittest.TestCase):
    def witness(self, old, new, change, path):
        issue, = compare(old, new)
        self.assertEqual(issue["status"], "breaking")
        self.assertEqual(issue["change"], change)
        self.assertEqual(issue["path"], "/inputSchema/properties/" + path)
        request = json.loads(json.dumps(issue["request"]))
        self.assertEqual(request["method"], "tools/call")
        self.assertEqual(request["params"]["name"], "lookup")
        args = request["params"]["arguments"]
        self.assertTrue(accepts(old["tools"][0]["inputSchema"], args))
        self.assertFalse(accepts(new["tools"][0]["inputSchema"], args))
        return args

    def test_existing_and_new_required_fields(self):
        for existing in (True, False):
            fields = {"query": dict(type="string", minLength=3), "scope": dict(type="string")}
            new = catalog(fields, ["scope", "query"])
            old = catalog(fields if existing else {"query": fields["query"]}, ["query"])
            args = self.witness(old, new, "required", "scope")
            self.assertNotIn("scope", args)
            self.assertGreaterEqual(len(args["query"]), 3)

    def test_nested_required_under_optional_array(self):
        item = dict(type="object", properties={"id": dict(type="integer", minimum=4),
                                               "a/b~": dict(type="boolean")}, required=["id"])
        old = catalog({"items": dict(type="array", minItems=2, items=item)})
        new = deepcopy(old)
        new["tools"][0]["inputSchema"]["properties"]["items"]["items"]["required"].append("a/b~")
        args = self.witness(old, new, "required", "items/items/properties/a~1b~0")
        self.assertEqual(len(args["items"]), 2)
        self.assertTrue(all(v["id"] >= 4 and "a/b~" not in v for v in args["items"]))

    def test_narrowed_type_and_integer_subtyping(self):
        for previous, current, expected in [(["integer", "null"], "integer", type(None)),
                                            ("string", "boolean", str), ("number", "integer", float)]:
            old = catalog({"arg": dict(type=previous)})
            new = catalog({"arg": dict(type=current)})
            args = self.witness(old, new, "type", "arg/type")
            self.assertIs(type(args["arg"]), expected)
        self.assertEqual(compare(new, old), [])

    def test_removed_enum_keeps_sibling_constraints(self):
        old = catalog({"q": dict(type="string", minLength=1), "mode": dict(enum=["old", "new"])}, ["q"])
        new = deepcopy(old)
        new["tools"][0]["inputSchema"]["properties"]["mode"]["enum"] = ["new"]
        args = self.witness(old, new, "enum", "mode/enum")
        self.assertEqual(args["mode"], "old")
        self.assertTrue(args["q"])

    def test_enum_distinguishes_boolean_from_integer(self):
        old = catalog({"arg": dict(enum=[False, 0, 1])})
        new = catalog({"arg": dict(enum=[0, 1])})
        self.assertIs(self.witness(old, new, "enum", "arg/enum")["arg"], False)

    def test_removed_enum_values_inside_array_are_individually_witnessed(self):
        old = catalog({"tags": dict(type="array", items=dict(enum=["a", "b", "c"]))})
        new = catalog({"tags": dict(type="array", items=dict(enum=["c"]))})
        issues = compare(old, new)
        self.assertEqual([i["request"]["params"]["arguments"] for i in issues],
                         [{"tags": ["a"]}, {"tags": ["b"]}])
        for issue in issues:
            self.assertEqual(issue["path"], "/inputSchema/properties/tags/items/enum")

    def test_unsupported_tool_does_not_hide_another_tools_break(self):
        old = catalog({"limit": dict(type="integer")})
        new = catalog({"limit": dict(type="integer")}, ["limit"])
        other = dict(name="complex", inputSchema={"type": "object", "allOf": []})
        old["tools"].append(other)
        new["tools"].insert(0, other)
        unknown, broken = compare(old, new)
        self.assertEqual((unknown["tool"], unknown["status"]), ("complex", "unanalyzable"))
        self.assertEqual((broken["tool"], broken["status"]), ("lookup", "breaking"))

    def test_reorder_optional_additions_and_widening(self):
        old = catalog({"a": dict(type="integer"), "b": dict(enum=["x", "y"])}, ["a", "b"])
        new = catalog({"b": dict(enum=["y", "x", "z"]), "extra": dict(type="string"),
                       "a": dict(type="number", description="new")}, ["b", "a"])
        new["tools"].insert(0, dict(name="extra", inputSchema=dict(type="object")))
        self.assertEqual(compare(old, new), [])

    def test_unreachable_type_change_does_not_invent_break(self):
        old = catalog({"x": dict(type=["string", "integer"], enum=["a"])})
        new = catalog({"x": dict(type="string", enum=["a"])})
        self.assertEqual(compare(old, new), [])

    def test_unknown_keywords_invalid_schema_and_no_witness(self):
        for schema in [{"oneOf": []}, {"$ref": "#"}, {"type": "bogus"},
                       {"type": "string", "minLength": 5, "maxLength": 2}]:
            old = catalog({"x": schema}, ["x"])
            new = catalog({"x": dict(type="integer")}, ["x"])
            issues = compare(old, new)
            self.assertTrue(issues)
            for issue in issues:
                self.assertEqual(issue["status"], "unanalyzable")
                self.assertNotIn("request", issue)
        unknown = catalog({"arg": {"pattern": "x"}})
        self.assertEqual(compare(unknown, unknown)[0]["status"], "unanalyzable")

    def test_profiles_and_tools_are_not_interchangeable(self):
        old = catalog({})
        for key, value in [("profile", "default"), ("protocolVersion", "other"),
                           ("capabilities", {"elicitation": {}}), ("tools", old["tools"] * 2)]:
            with self.assertRaises(ValueError):
                compare(old, {**old, key: value})
        other = catalog({})
        other["tools"][0]["name"] = "different"
        self.assertEqual(compare(old, other)[0]["status"], "unanalyzable")

    def test_cli_exit_codes(self):
        with tempfile.TemporaryDirectory() as root:
            a, b = Path(root) / "old.json", Path(root) / "new.json"
            a.write_text(json.dumps(catalog({})), encoding="utf-8")
            for code, schema in [(0, catalog({})), (1, catalog({"q": dict(type="string")}, ["q"])),
                                 (2, catalog({"x": {"anyOf": []}}))]:
                b.write_text(json.dumps(schema), encoding="utf-8")
                result = subprocess.run([sys.executable, "-B", Path(__file__).with_name("mcp_schema.py"),
                                         a, b], capture_output=True, text=True, timeout=15)
                self.assertEqual(result.returncode, code, result.stderr)
                self.assertEqual(json.loads(result.stdout)["status"],
                                 ["compatible", "breaking", "unanalyzable"][code])
