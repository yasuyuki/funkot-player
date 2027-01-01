"""Validate JSON values against spec/schemas with the standard library alone.

It implements the JSON Schema Draft 2020-12 keywords that those schemas use and
refuses a schema with any other keyword, so an unchecked rule cannot look checked.
"""

import json
import re
from pathlib import Path

SCHEMA_DIR = Path(__file__).resolve().parents[1] / "spec" / "schemas"
DRAFT = "https://json-schema.org/draft/2020-12/schema"

ANNOTATIONS = {"$schema", "$id", "$defs", "title", "description", "default"}
ASSERTIONS = {
    "$ref", "oneOf", "type", "const", "enum", "pattern", "minLength", "maxLength", "minimum",
    "maximum", "properties", "required", "additionalProperties", "minProperties", "items",
    "minItems", "contains", "uniqueItems",
}
TYPES = {
    "null": lambda value: value is None,
    "boolean": lambda value: isinstance(value, bool),
    "integer": lambda value: _is_number(value) and (isinstance(value, int) or value.is_integer()),
    "string": lambda value: isinstance(value, str),
    "array": lambda value: isinstance(value, list),
    "object": lambda value: isinstance(value, dict),
}


class SchemaError(Exception):
    """The schema itself is unusable."""


class ValidationError(ValueError):
    """The value does not match the schema."""


def _is_number(value):
    return isinstance(value, (int, float)) and not isinstance(value, bool)


def _refuse_duplicates(pairs):
    members = dict(pairs)
    if len(members) != len(pairs):
        raise ValueError("duplicate object member")
    return members


def _refuse_constant(name):
    raise ValueError(f"{name} is not JSON")


def parse(text):
    """Parse strict JSON: no duplicate members, NaN or Infinity."""
    try:
        return json.loads(
            text, object_pairs_hook=_refuse_duplicates, parse_constant=_refuse_constant
        )
    except RecursionError as error:
        raise ValueError("nesting is too deep") from error


def _canonical(value):
    """A comparable form in which true differs from 1, and 1 equals 1.0."""
    if isinstance(value, dict):
        return ("object", frozenset((key, _canonical(item)) for key, item in value.items()))
    if isinstance(value, list):
        return ("array", tuple(_canonical(item) for item in value))
    return ("number" if _is_number(value) else type(value).__name__, value)


def _search(pattern, text):
    # Python's $ also matches before a final newline. JSON Schema's does not.
    if pattern.endswith("$"):
        pattern = pattern[:-1] + r"\Z"
    return re.search(pattern, text)


class Schema:
    def __init__(self, document):
        self.document = document
        if document.get("$schema") != DRAFT:
            raise SchemaError(f"$schema must be {DRAFT}")
        self._check_keywords(document, "#")

    @classmethod
    def load(cls, name):
        path = SCHEMA_DIR / f"{name}.schema.json"
        return cls(parse(path.read_text(encoding="utf-8")))

    def validate(self, value, definition=None):
        """Raise ValidationError unless value matches the root or the named $defs entry."""
        self._validate(value, {"$ref": f"#/$defs/{definition}"} if definition else self.document, "$")

    def _check_keywords(self, node, where):
        if not isinstance(node, dict):
            raise SchemaError(f"{where} is not a schema object")
        unknown = node.keys() - ANNOTATIONS - ASSERTIONS
        if unknown:
            raise SchemaError(f"{where} uses unsupported keywords {sorted(unknown)}")
        if "$ref" in node:
            self._resolve(node["$ref"])
        for name in _types(node):
            if name not in TYPES:
                raise SchemaError(f"{where} uses unsupported type {name!r}")
        for keyword in ("items", "contains"):
            if keyword in node:
                self._check_keywords(node[keyword], f"{where}/{keyword}")
        if not isinstance(node.get("additionalProperties", False), bool):
            self._check_keywords(node["additionalProperties"], f"{where}/additionalProperties")
        for index, branch in enumerate(node.get("oneOf", [])):
            self._check_keywords(branch, f"{where}/oneOf/{index}")
        for keyword in ("properties", "$defs"):
            for name, child in node.get(keyword, {}).items():
                self._check_keywords(child, f"{where}/{keyword}/{name}")

    def _resolve(self, reference):
        prefix = "#/$defs/"
        name = reference.removeprefix(prefix)
        definitions = self.document.get("$defs", {})
        if not reference.startswith(prefix) or name not in definitions:
            raise SchemaError(f"cannot resolve $ref {reference!r}")
        return definitions[name]

    def _matches(self, value, node, where):
        try:
            self._validate(value, node, where)
        except ValidationError:
            return False
        return True

    def _validate(self, value, node, where):
        def require(condition, problem):
            if not condition:
                raise ValidationError(f"{where}: {problem}")

        if "$ref" in node:
            self._validate(value, self._resolve(node["$ref"]), where)
        if "type" in node:
            names = _types(node)
            require(any(TYPES[name](value) for name in names), f"is not {' or '.join(names)}")
        if "const" in node:
            require(_canonical(value) == _canonical(node["const"]), f"is not {node['const']!r}")
        if "enum" in node:
            allowed = [_canonical(item) for item in node["enum"]]
            require(_canonical(value) in allowed, f"is not one of {node['enum']}")
        if "oneOf" in node:
            count = sum(self._matches(value, branch, where) for branch in node["oneOf"])
            require(count == 1, f"matches {count} of the {len(node['oneOf'])} oneOf forms, not 1")

        if isinstance(value, str):
            if "pattern" in node:
                require(_search(node["pattern"], value), f"does not match {node['pattern']}")
            require(len(value) >= node.get("minLength", 0), "is too short")
            require(len(value) <= node.get("maxLength", len(value)), "is too long")
        elif _is_number(value):
            require(value >= node.get("minimum", value), f"is less than {node.get('minimum')}")
            require(value <= node.get("maximum", value), f"is more than {node.get('maximum')}")
        elif isinstance(value, list):
            require(len(value) >= node.get("minItems", 0), "has too few items")
            if "items" in node:
                for index, item in enumerate(value):
                    self._validate(item, node["items"], f"{where}[{index}]")
            if "contains" in node:
                found = any(self._matches(item, node["contains"], where) for item in value)
                require(found, "has no item that matches contains")
            if node.get("uniqueItems"):
                require(len({_canonical(item) for item in value}) == len(value), "repeats an item")
        elif isinstance(value, dict):
            require(len(value) >= node.get("minProperties", 0), "has too few members")
            properties = node.get("properties", {})
            missing = [name for name in node.get("required", []) if name not in value]
            require(not missing, f"lacks {missing}")
            additional = node.get("additionalProperties", True)
            for name, item in value.items():
                if name in properties:
                    self._validate(item, properties[name], f"{where}.{name}")
                elif additional is False:
                    require(False, f"has unknown member {name!r}")
                elif additional is not True:
                    self._validate(item, additional, f"{where}.{name}")


def _types(node):
    names = node.get("type", [])
    return [names] if isinstance(names, str) else names
