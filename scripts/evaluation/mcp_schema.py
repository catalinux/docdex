"""Compare T05 tools/list exports offline. Exit 0 compatible, 1 breaking, 2 inconclusive."""
import argparse
import json
import math
from pathlib import Path
import re
import tempfile

from daemon import serve


TYPES = ("null", "boolean", "integer", "number", "string", "array", "object")
LIMITS = {"minLength", "maxLength", "minimum", "maximum", "minItems", "maxItems"}
KEYS = LIMITS | {"type", "description", "title", "default", "enum", "required", "properties", "pattern",
                 "additionalProperties", "items", "uniqueItems"}
# Only the ASCII identifier rule used by docdex_session_sync has known semantics here.
SESSION_ID_PATTERN = "^[a-zA-Z0-9._:/@-]+$"
MISSING = object()


def pointer(path, key):
    return path + "/" + key.replace("~", "~0").replace("/", "~1")


def types(schema):
    raw = schema.get("type", list(TYPES))
    names = [raw] if isinstance(raw, str) else raw
    if (not isinstance(names, list) or not names or any(t not in TYPES for t in names)
            or len(set(names)) != len(names)):
        raise ValueError("type")
    return set(names) | ({"integer"} if "number" in names else set())


def kind(value):
    if isinstance(value, float) and value.is_integer():
        return "integer"
    return {str: "string", bool: "boolean", int: "integer", float: "number", list: "array",
            dict: "object", type(None): "null"}[type(value)]


def same_json(a, b):
    # Python equates True and 1 even inside nested capability maps and array items.
    if kind(a) != kind(b):
        return False
    if isinstance(a, dict):
        return a.keys() == b.keys() and all(same_json(v, b[k]) for k, v in a.items())
    if isinstance(a, list):
        return len(a) == len(b) and all(same_json(x, y) for x, y in zip(a, b))
    return a == b


def member(value, choices):
    return any(same_json(value, other) for other in choices)


def unsupported(schema, path):
    if not isinstance(schema, dict):
        return path
    extra = schema.keys() - KEYS
    if extra:
        return pointer(path, min(extra))
    if "pattern" in schema and schema["pattern"] != SESSION_ID_PATTERN:
        return path + "/pattern"
    try:
        types(schema)
    except ValueError:
        return path + "/type"
    for key in sorted(LIMITS & schema.keys()):
        value = schema[key]
        if key in ("minimum", "maximum"):
            if type(value) not in (int, float) or not math.isfinite(value):
                return pointer(path, key)
        elif type(value) is not int or value < 0:
            return pointer(path, key)
    for key in ("additionalProperties", "uniqueItems"):
        if key in schema and type(schema[key]) is not bool:
            return pointer(path, key)
    enum = schema.get("enum", [None])
    if not isinstance(enum, list) or not enum or any(isinstance(v, (list, dict)) for v in enum):
        return path + "/enum"
    props = schema.get("properties", {})
    if not isinstance(props, dict):
        return path + "/properties"
    required = schema.get("required", [])
    if (not isinstance(required, list) or any(not isinstance(k, str) for k in required)
            or len(required) != len(set(required))):
        return path + "/required"
    for key in sorted(props):
        issue = unsupported(props[key], pointer(path + "/properties", key))
        if issue:
            return issue
    if "items" in schema:
        return unsupported(schema["items"], path + "/items")


def accepts(schema, value):
    """Validate a complete witness against the supported JSON Schema subset."""
    t = kind(value)
    if t not in types(schema) or ("enum" in schema and not member(value, schema["enum"])):
        return False
    if t == "object":
        props = schema.get("properties", {})
        return (set(schema.get("required", [])) <= value.keys()
                and all(accepts(props[k], v) if k in props else schema.get("additionalProperties", True)
                        for k, v in value.items()))
    if t == "array":
        return (schema.get("minItems", 0) <= len(value) <= schema.get("maxItems", math.inf)
                and all(accepts(schema.get("items", {}), v) for v in value)
                and (not schema.get("uniqueItems") or all(
                    not member(v, value[:i]) for i, v in enumerate(value))))
    if t == "string":
        return (schema.get("minLength", 0) <= len(value) <= schema.get("maxLength", math.inf)
                and ("pattern" not in schema or re.fullmatch(SESSION_ID_PATTERN, value) is not None))
    if t in ("integer", "number"):
        return schema.get("minimum", -math.inf) <= value <= schema.get("maximum", math.inf)
    return True


def example(schema, wanted=TYPES):
    """One old value of a requested kind. Bound synthesis and fail closed."""
    if "enum" in schema:
        return next((v for v in schema["enum"] if kind(v) in wanted and accepts(schema, v)), MISSING)
    for t in TYPES:
        if t not in wanted or t not in types(schema):
            continue
        if t == "object":
            props = schema.get("properties", {})
            value = {k: example(props.get(k, {})) for k in schema.get("required", [])}
            if MISSING in value.values():
                continue
        elif t == "array":
            size = schema.get("minItems", 0)
            if size > 256:
                continue
            value = array_example(schema, size)
            if value is MISSING:
                continue
        elif t == "string":
            if schema.get("minLength", 0) > 4096:
                continue
            value = "x" * max(schema.get("minLength", 0), int("pattern" in schema))
        elif t in ("integer", "number"):
            low, high = schema.get("minimum", -math.inf), schema.get("maximum", math.inf)
            value = max(low, min(high, 0))
            if t == "integer":
                value = math.ceil(value) if value >= 0 else math.floor(value)
            elif kind(value) == "integer":
                value += min(.5, (high - value) / 2) if high > value else -min(.5, (value - low) / 2)
        else:
            value = False if t == "boolean" else None
        if kind(value) == t and accepts(schema, value):
            return value
    return MISSING


def alternatives(schema):
    """Bounded scalar alternatives for unique arrays and newly added enums."""
    if "enum" in schema:
        yield from schema["enum"]
        return
    for t in TYPES:
        value = example(schema, [t])
        if value is not MISSING:
            yield value
    yield True
    for i in range(1, 257):
        yield i
        yield -i
        yield str(i).rjust(min(schema.get("minLength", 0), 4096), "x")


def array_example(schema, size, first=MISSING):
    if not size:
        return []
    items = schema.get("items", {})
    if first is MISSING:
        first = example(items)
    if first is MISSING:
        return MISSING
    if size == 1 or not schema.get("uniqueItems"):
        return [first] * size
    values = [first]
    for other in alternatives(items):
        if accepts(items, other) and not member(other, values):
            values.append(other)
            if len(values) == size:
                return values
    return MISSING


def changes(old, new, path):
    """Yield the changed schema pointer and a candidate lifted through each parent."""
    lost = types(old) - types(new)
    if lost:
        value = example(old, lost)
        if value is not MISSING or "enum" not in old:
            yield "type", path + "/type", value

    if "enum" in new:
        if "enum" in old:
            for v in old["enum"]:
                if accepts(old, v) and not member(v, new["enum"]):
                    yield "enum", path + "/enum", v
        else:
            # Adding an enum can restrict a previously open domain.
            value = next((v for v in alternatives(old)
                          if accepts(old, v) and not member(v, new["enum"])), MISSING)
            yield "enum", path + "/enum", value

    for key in sorted(LIMITS | {"additionalProperties", "uniqueItems", "pattern"}):
        if old.get(key) != new.get(key):
            yield key, pointer(path, key), MISSING

    common = types(old) & types(new)
    if "object" in common and "enum" not in old:
        props, updated = old.get("properties", {}), new.get("properties", {})
        base = None
        added = set(new.get("required", [])) - set(old.get("required", []))
        if added:
            base = example(old, ["object"])
            for key in sorted(added):
                yield "required", pointer(path + "/properties", key), base
        if not new.get("additionalProperties", True):
            for key in sorted(props.keys() - updated.keys()):
                yield "removed", pointer(path + "/properties", key), MISSING
        # A required name need not be declared in properties. Its old schema
        # was unconstrained, unlike a genuinely new optional property.
        existing = props.keys() | set(old.get("required", []))
        for key in sorted(existing & updated.keys()):
            child = pointer(path + "/properties", key)
            for change, issue, value in changes(props.get(key, {}), updated[key], child):
                if base is None:
                    base = example(old, ["object"])
                if base is MISSING or value is MISSING:
                    yield change, issue, MISSING
                else:
                    yield change, issue, {**base, key: value}
    if "array" in common and "enum" not in old and "items" in new and old.get("maxItems") != 0:
        for change, issue, value in changes(old.get("items", {}), new["items"], path + "/items"):
            size = max(1, old.get("minItems", 0))
            args = array_example(old, size, value) if size <= 256 and value is not MISSING else MISSING
            yield change, issue, args


def schemas(catalog):
    result = {}
    for tool in catalog["tools"]:
        name = tool["name"]
        if not isinstance(name, str) or not name or name in result:
            raise ValueError(f"invalid or duplicate tool {name!r}")
        result[name] = tool["inputSchema"]
    if not result:
        raise ValueError("empty catalog")
    return result


def compare(before, after):
    profile = before["profile"]
    if not isinstance(profile, str) or not profile or any(
            not same_json(before.get(k), after.get(k)) for k in ("profile", "protocolVersion", "capabilities")):
        raise ValueError("different client profiles")
    old, new = schemas(before), schemas(after)
    results = []
    for name in sorted(old):
        root = "/inputSchema"
        info = dict(profile=profile, tool=name)
        if name not in new:
            results.append(dict(info, status="unanalyzable", path=root, reason="missing tool"))
            continue
        a, b = old[name], new[name]
        bad = unsupported(a, root) or unsupported(b, root)
        if bad or a.get("type") != "object" or b.get("type") != "object":
            results.append(dict(info, status="unanalyzable", path=bad or root + "/type",
                                reason="unsupported schema"))
            continue
        for change, path, args in changes(a, b, root):
            if args is MISSING or not accepts(a, args) or accepts(b, args):
                results.append(dict(info, status="unanalyzable", path=path, change=change,
                                    reason="no verified witness"))
                continue
            request = dict(jsonrpc="2.0", id=1, method="tools/call", params=dict(name=name, arguments=args))
            results.append(dict(info, status="breaking", path=path, change=change, request=request))
    return results


def capture_legacy(binary):
    """Capture pre-T54 revisions with the evaluation client's fixed legacy profile."""
    with tempfile.TemporaryDirectory() as root:
        repo = Path(root).resolve() / "repo"
        repo.mkdir()
        (repo / "README.md").write_text("# test\n", encoding="utf-8")
        with serve(binary.resolve(strict=True), repo, allow_missing_build_info=True) as client:
            result = client.rpc("tools/list", {})
            if result.get("nextCursor"):
                raise ValueError("paginated catalog")
            return dict(profile="legacy", protocolVersion="2025-03-26", capabilities={},
                        build=client.build, tools=result["tools"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--capture-legacy", action="store_true", help="capture BINARY to a new JSON file")
    parser.add_argument("before", type=Path, metavar="OLD_OR_BINARY")
    parser.add_argument("after", type=Path, metavar="NEW_OR_OUTPUT")
    args = parser.parse_args()
    try:
        if args.capture_legacy:
            snapshot = capture_legacy(args.before)
            schemas(snapshot)
            with args.after.open("x", encoding="utf-8") as file:
                json.dump(snapshot, file, indent=2)
            return 0
        before, after = [json.loads(p.read_text(encoding="utf-8")) for p in (args.before, args.after)]
        issues = compare(before, after)
    except (OSError, KeyError, TypeError, ValueError, OverflowError, RecursionError, AttributeError) as exc:
        parser.error(str(exc))
    breaking = any(i["status"] == "breaking" for i in issues)
    status = "breaking" if breaking else "unanalyzable" if issues else "compatible"
    print(json.dumps(dict(profile=before["profile"], status=status, issues=issues), indent=2))
    return 1 if breaking else 2 if issues else 0


if __name__ == "__main__":
    raise SystemExit(main())
