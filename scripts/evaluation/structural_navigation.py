"""Verify a read-only navigation proposal against the committed source and symbol index."""
import ast
from dataclasses import dataclass
from pathlib import PurePosixPath
import re

from agent_driver import DEFINITION_KINDS, navigation_terms


PYTHON_FUNCTIONS = (ast.FunctionDef, ast.AsyncFunctionDef)
PYTHON_DEFINITIONS = (*PYTHON_FUNCTIONS, ast.ClassDef)
RUST_EXPORT = re.compile(
    r"^pub(?:\([^\n()]*\))?[ \t]+use[ \t]+(?:self::)?(\w+)::(\w+)(?:[ \t]+as[ \t]+(\w+))?;[ \t]*$",
    re.MULTILINE,
)
RUST_NONCODE = re.compile(
    r"""//[^\n]*|/\*|(?:br|cr|r)(?P<hashes>#*)"|'(?:\\.|[^'\\\n])'|"(?:[^"\\]|\\.)*(?:"|\Z)""",
    re.DOTALL,
)
BLOCK_DELIMITER = re.compile(r"/\*|\*/")


def rust_code(source):
    """Mask comments and literals without moving source lines or offsets."""
    parts = []
    offset = 0
    while match := RUST_NONCODE.search(source, offset):
        parts.append(source[offset:match.start()])
        end = match.end()
        if match[0] == "/*":
            depth = 1
            for delimiter in BLOCK_DELIMITER.finditer(source, end):
                depth += 1 if delimiter[0] == "/*" else -1
                if not depth:
                    end = delimiter.end()
                    break
            else:
                end = len(source)
        elif match["hashes"] is not None:
            closing = '"' + match["hashes"]
            start = source.find(closing, end)
            end = len(source) if start < 0 else start + len(closing)
        parts.append(re.sub(r"[^\n]", " ", source[match.start():end]))
        offset = end
    parts.append(source[offset:])
    return "".join(parts)


@dataclass(frozen=True)
class Definition:
    path: str
    name: str
    line: int


@dataclass(frozen=True)
class Verification:
    definition: Definition | None = None
    reason: str = "insufficient_evidence"


def python_definitions(tree, prefix=""):
    """Names are assigned by lexical class scope; nested functions are excluded."""
    for node in tree.body:
        if isinstance(node, PYTHON_DEFINITIONS):
            name = f"{prefix}{node.name}"
            yield name, node
            if isinstance(node, ast.ClassDef):
                yield from python_definitions(node, f"{name}.")


def indexed_definitions(packet, path):
    if packet.get("file") != path or packet.get("outcome", {}).get("status", "ok") != "ok":
        return []
    definitions = []
    for item in packet["symbols"]:
        span = item["range"]
        start, end = span["start_line"], span["end_line"]
        if end > start and span.get("end_col") == 1:
            end -= 1
        if item["kind"] in DEFINITION_KINDS and 0 < start <= end:
            definitions.append((start, end, item))
    return definitions


def forwarded_method(node):
    if not isinstance(node, PYTHON_FUNCTIONS):
        return None
    arguments = [*node.args.posonlyargs, *node.args.args]
    if not arguments or arguments[0].arg != "self" or node.decorator_list:
        return None
    body = node.body[1:] if ast.get_docstring(node) is not None else node.body
    if len(body) != 1 or not isinstance(body[0], ast.Return):
        return None
    value = body[0].value
    if isinstance(value, ast.Await):
        value = value.value
    if (isinstance(value, ast.Call) and isinstance(value.func, ast.Attribute)
            and isinstance(value.func.value, ast.Name) and value.func.value.id == "self"):
        return value.func.attr
    return None


def resolve_export(path, possible, name, lookup, import_targets, read_file):
    targets = possible.intersection(import_targets(path))
    if len(targets) != 1:
        return None
    target = targets.pop()
    declarations = [start for start, _, item in indexed_definitions(lookup(target), target)
                    if item["name"] == name]
    if len(declarations) != 1:
        return None
    line = declarations[0]
    source = read_file(target)
    if target.endswith(".py"):
        root = ast.parse(source)
        if not any(node.lineno == line and node.name == name
                   for node in root.body if isinstance(node, PYTHON_DEFINITIONS)):
            return None
    else:
        lines = source.splitlines()
        if line > len(lines) or not re.match(
            rf"^pub(?:\([^)]*\))?\s+(?:(?:async|unsafe|const)\s+)*"
            rf"(?:fn|struct|enum|trait|type|const)\s+{re.escape(name)}\b", lines[line - 1]
        ):
            return None
    return Definition(target, name, line)


def rust_export(path, proposal, source, lookup, import_targets, read_file):
    origin = PurePosixPath(path)
    base = origin.parent if origin.name in {"lib.rs", "main.rs", "mod.rs"} else origin.with_suffix("")
    bare = proposal.rsplit("::", 1)[-1]
    if proposal != bare and (base.parts[:1] != ("src",)
                             or proposal != "::".join(("crate", *base.parts[1:], bare))):
        return None
    matches = [(module, name) for module, name, alias in RUST_EXPORT.findall(rust_code(source))
               if (alias or name) == bare]
    if len(matches) != 1:
        return None
    if any(item["name"] == bare for _, _, item in indexed_definitions(lookup(path), path)):
        return None
    module, name = matches[0]
    possible = {(base / f"{module}.rs").as_posix(), (base / module / "mod.rs").as_posix()}
    return resolve_export(path, possible, name, lookup, import_targets, read_file)


def python_export(path, proposal, tree, lookup, import_targets, read_file):
    origin = PurePosixPath(path)
    bare = proposal.rsplit(".", 1)[-1]
    if origin.name != "__init__.py" or proposal not in (bare, f"{origin.parent.name}.{bare}"):
        return None
    if any(isinstance(node, PYTHON_DEFINITIONS) and node.name == bare for node in tree.body):
        return None
    if any(isinstance(node, ast.Name) and node.id == bare and isinstance(node.ctx, (ast.Store, ast.Del))
           for node in ast.walk(tree)):
        return None
    bindings = [(node, alias) for node in ast.walk(tree) if isinstance(node, (ast.ImportFrom, ast.Import))
                for alias in node.names if (alias.asname or alias.name.split(".", 1)[0]) == bare]
    if len(bindings) != 1:
        return None
    binding, alias = bindings[0]
    if (binding not in tree.body or not isinstance(binding, ast.ImportFrom) or binding.level != 1
            or not binding.module or "." in binding.module or alias.asname != bare):
        return None
    module, name = binding.module, alias.name
    possible = {(origin.parent / f"{module}.py").as_posix(), (origin.parent / module / "__init__.py").as_posix()}
    return resolve_export(path, possible, name, lookup, import_targets, read_file)


def python_delegation(path, proposal, tree, source, window, task, lookup):
    nodes = list(python_definitions(tree))
    proposals = [(name, node) for name, node in nodes if proposal in (name, node.name)]
    if len(proposals) != 1:
        return None
    wrapper_name, wrapper = proposals[0]
    bare = forwarded_method(wrapper)
    if "." not in wrapper_name or bare is None:
        return None
    target_name = f"{wrapper_name.rsplit('.', 1)[0]}.{bare}"
    start, end = window
    if target_name == wrapper_name or max(start, wrapper.lineno) <= min(end, wrapper.end_lineno):
        return None
    candidates = [node for name, node in nodes if name == target_name and isinstance(node, PYTHON_FUNCTIONS)
                  and max(start, node.lineno) <= min(end, node.end_lineno)]
    if len(candidates) != 1:
        return None
    target = candidates[0]
    first, last = max(start, target.lineno), min(end, target.end_lineno)
    if last - first + 1 <= (end - start + 1) / 2:
        return None
    evidence = "\n".join(source.splitlines()[first - 1:last])
    if len(navigation_terms(task).intersection(navigation_terms(evidence))) < 2:
        return None
    spans = {(item["name"], line) for line, _, item in indexed_definitions(lookup(path), path)}
    if {(wrapper.name, wrapper.lineno), (target.name, target.lineno)} <= spans:
        return Definition(path, target_name, target.lineno)
    return None


def verify_definition(path, proposal, window, task, *, read_file, lookup, import_targets):
    """Follow a scoped re-export or an evidenced direct return to its implementation."""
    suffix = PurePosixPath(path).suffix
    start, end = window
    if (not proposal or suffix not in {".rs", ".py"}
            or type(start) is not int or type(end) is not int or not 0 < start <= end <= start + 32):
        return Verification()
    source = read_file(path)
    if not source:
        return Verification()
    if suffix == ".rs":
        declaration = rust_export(path, proposal, source, lookup, import_targets, read_file)
        return Verification(declaration, "reexport") if declaration else Verification()
    tree = ast.parse(source)
    declaration = python_export(path, proposal, tree, lookup, import_targets, read_file)
    if declaration:
        return Verification(declaration, "reexport")
    delegate = python_delegation(path, proposal, tree, source, window, task, lookup)
    if delegate:
        return Verification(delegate, "direct_delegation")
    return Verification()
