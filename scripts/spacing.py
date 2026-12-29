"""Generate native spacing constants from the design system's CSS tokens."""
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[1]
CSS = (ROOT / "design/tokens.css").read_text()
BASE, PHONE = CSS.split("@media (max-width:760px)", 1)
TOKENS = """detail-gap control-gap item-gap block-gap group-gap section-gap
tree-indent tree-icon action-face rail-inset row-inset menu-inset dialog-inset reply-gap
turn-gap field-gap gutter settings-gap settings-inset settings-row settings-field
settings-width agent-field form-height menu-row menu-gap menu-trailing
field-inset bubble-inset bubble-vertical hit row bar
composer-inset composer-text-inset composer-row-gap composer-tool-gap
composer-radius composer-control-radius composer-line composer-limit send-face""".split()
HEADER = "// Generated from design/tokens.css by python3 scripts/spacing.py.\n"


def values(section):
    return dict(re.findall(r"--([\w-]+):\s*([^;]+);", section))


def resolve(table, key):
    value = table[key]
    if ref := re.fullmatch(r"var\(--([\w-]+)\)", value):
        return resolve(table, ref[1])
    units = int(value.removesuffix("px"))
    if units % 4:
        raise ValueError(f"{key} must use the 4-point grid")
    return units


def camel(key):
    first, *rest = key.split("-")
    return first + "".join(word.title() for word in rest)


def write(path, content):
    file = ROOT / path
    if not file.exists() or file.read_text() != content:
        file.write_text(content)


desktop = values(BASE.split(":root[data-theme", 1)[0])
mobile = desktop | values(PHONE.split("@media", 1)[0])
rust = HEADER
swift = HEADER + "import CoreGraphics\n\nenum Spacing {\n"
kotlin = HEADER + "package dev.stoat.mobile\n\nimport androidx.compose.ui.unit.dp\n\ninternal object Spacing {\n"
for name in ["picker-width", "picker-height", "pane-gap", "pane-radius", "pane-min-width", "pane-min-height"]:
    rust += f"pub const {name.upper().replace('-', '_')}: f32 = {resolve(desktop, name)}.;\n"
for name in TOKENS:
    pt = resolve(desktop, name)
    dp = resolve(mobile, name)
    rust += f"pub const {name.upper().replace('-', '_')}: f32 = {pt}.;\n"
    swift += f"    static let {camel(name)}: CGFloat = {dp}\n"
    kotlin += f"    val {camel(name)} = {dp}.dp\n"
write("src/spacing.rs", rust)
write("ios/Stoat/UI/Spacing.swift", swift + "}\n")
write("android/app/src/main/java/dev/stoat/mobile/Spacing.kt", kotlin + "}\n")
