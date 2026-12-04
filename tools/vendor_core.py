#!/usr/bin/env python3
"""Copy core crates from horizon-ports/core into a native mod folder.

Horizon refuses dependencies whose path leaves the mod folder, so each mod carries its own
copy of the core crates it uses, under <mod>/src/core/<crate>/ (a native package may only hold Rust
sources and .toml files under src/, besides assets/ and data/). The copied Cargo.toml no longer
refers to the horizon-ports workspace.

Usage: tools/vendor_core.py <mod folder> <crate> [<crate> ...]
Example: tools/vendor_core.py mods/food_hud food
"""
import re
import shutil
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CORE = ROOT / "horizon-ports" / "core"

WORKSPACE_FIELDS = {
    "edition.workspace = true": 'edition = "2021"',
    "rust-version.workspace = true": 'rust-version = "1.85"',
    "license.workspace = true": 'license = "MIT"',
    "publish.workspace = true": "publish = false",
}


def vendor(mod_dir: Path, crate: str, done: set) -> None:
    if crate in done:
        return
    done.add(crate)
    src = CORE / crate
    if not (src / "Cargo.toml").is_file():
        sys.exit(f"unknown core crate: {crate}")
    dst = mod_dir / "src" / "core" / crate
    if dst.exists():
        shutil.rmtree(dst)
    shutil.copytree(src / "src", dst / "src")
    text = (src / "Cargo.toml").read_text()
    for old, new in WORKSPACE_FIELDS.items():
        text = text.replace(old, new)
    # Lints come from the horizon-ports workspace: drop the reference.
    text = re.sub(r"\n\[lints\]\nworkspace = true\n?", "\n", text)
    # Path dependencies on sibling core crates stay siblings inside the mod.
    for dep in re.findall(r'path = "\.\./([a-z0-9-]+)"', text):
        vendor(mod_dir, dep, done)
    (dst / "Cargo.toml").write_text(text)
    print(f"vendored {crate} -> {dst.relative_to(ROOT)}")


def main() -> None:
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    mod_dir = (ROOT / sys.argv[1]).resolve()
    if not (mod_dir / "horizon-mod.toml").is_file():
        sys.exit(f"{mod_dir} has no horizon-mod.toml")
    done: set = set()
    for crate in sys.argv[2:]:
        vendor(mod_dir, crate, done)


if __name__ == "__main__":
    main()
