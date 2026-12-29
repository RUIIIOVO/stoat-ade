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


def resolve(table, key, parents=()):
    """Resolve lengths, aliases and sums of named lengths shared with CSS."""
    if key in parents:
        raise ValueError(f"circular spacing reference: {' -> '.join((*parents, key))}")
    value = table[key]
    if re.fullmatch(r"\d+px", value):
        units = int(value[:-2])
    else:
        # Only integer multiples of named lengths, e.g. 2 * var(--title-inset).
        terms = value[5:-1].split("+") if value.startswith("calc(") and value.endswith(")") else [value]
        units = 0
        for term in terms:
            ref = re.fullmatch(r"(?:(\d+)\s*\*\s*)?var\(--([\w-]+)\)", term.strip())
            if not ref:
                raise ValueError(f"unsupported spacing expression for {key}: {value}")
            units += int(ref[1] or 1) * resolve(table, ref[2], (*parents, key))
    if units % 4 or (re.fullmatch(r"s\d+", key) and units != 4 * int(key[1:])):
        raise ValueError(f"{key} must use the 4-point grid, got {units}")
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
desktop_tokens = """grid-unit window-inset window-controls-width pane-gap pane-radius pane-min-width pane-min-height
title-inset title-hit title-action-gap title-cluster-gap title-label-inset title-stack-height
title-icon title-trailing rail rail-compact rail-narrow drawer-width rail-brand-size
rail-shortcut-row rail-shortcut-gap rail-row-gap rail-divider-gap rail-project-gap rail-host-gap rail-footer-row
radius radius-panel radius-dialog menu-radius option-inset compact-gutter overlay-gap
dialog-width dialog-header dialog-action-gap settings-header
picker-width picker-height picker-filter-width picker-key-height picker-indent picker-section-gap
choice-width choice-inset choice-row choice-radius project-row project-compact-row project-row-gap
project-radius choice-key-width choice-key-height choice-status-height session-menu-width
session-menu-min session-menu-radius session-menu-icon session-menu-divider
session-dialog-width session-dialog-radius thread-width thread-edge-gap welcome-icon message-icon message-action
message-time-width message-meta-gap code-inset list-indent bubble-radius recipient-height""".split()

# The first icon column, top controls and footer share the same center inset.
if resolve(desktop, "rail-footer") != resolve(desktop, "bar") + 2 * resolve(desktop, "window-inset"):
    raise ValueError("rail and title bar must have equal optical center insets")
for name in desktop_tokens:
    rust += f"pub const {name.upper().replace('-', '_')}: f32 = {resolve(desktop, name)}.;\n"
for name in TOKENS:
    pt = resolve(desktop, name)
    dp = resolve(mobile, name)
    rust += f"pub const {name.upper().replace('-', '_')}: f32 = {pt}.;\n"
    swift += f"    static let {camel(name)}: CGFloat = {dp}\n"
    kotlin += f"    val {camel(name)} = {dp}.dp\n"
rust += """
/// Reserve whole spacing units without rounding glyph or stroke positions.
pub fn ceil_to_grid(value: f32) -> f32 {
    (value / GRID_UNIT).ceil() * GRID_UNIT
}
"""
write("src/spacing.rs", rust)
write("ios/Stoat/UI/Spacing.swift", swift + "}\n")
write("android/app/src/main/java/dev/stoat/mobile/Spacing.kt", kotlin + "}\n")
