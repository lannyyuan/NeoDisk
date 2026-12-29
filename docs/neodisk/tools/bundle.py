#!/usr/bin/env python3
"""Makes target/bundle/NeoDisk.app from a release build.

    python3 docs/neodisk/tools/bundle.py [binary]

Name and version come from src/brand.rs, the version of SquirrelDisk it is
based on from Cargo.toml. macOS builds the "About NeoDisk" window from what is
in here: Info.plist, and Credits.rtf in English and Chinese. Signed ad hoc, on
this Mac only; nothing is installed. Upstream's own scripts/bundle-macos.sh
and release scripts are not used and still make SquirrelDisk.
"""
import datetime
import os
import plistlib
import re
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(HERE)))
APP = os.path.join(ROOT, "target", "bundle", "NeoDisk.app")
BUNDLE_ID = "local.anaos.neodisk"  # not SquirrelDisk's com.squirreldisk.app: both can be there
SOURCE = "https://github.com/adileo/squirreldisk"


def read(path):
    with open(os.path.join(ROOT, path), encoding="utf-8") as f:
        return f.read()


def brand(name):
    return re.search(rf'pub const {name}: &str = "([^"]+)";', read("src/brand.rs")).group(1)


def rtf(lines):
    """Centred lines of text; a line that is a web address becomes a link."""
    def esc(s):
        units = memoryview(s.encode("utf-16-le")).cast("H")
        return "".join("\\" + chr(u) if chr(u) in "\\{}" else chr(u) if u < 128 else f"\\u{u - 65536 if u > 32767 else u}?" for u in units)
    out = [f'{{\\field{{\\*\\fldinst{{HYPERLINK "{l}"}}}}{{\\fldrslt {l}}}}}' if l.startswith("https://") else esc(l) for l in lines]
    return "{\\rtf1\\ansi{\\fonttbl\\f0\\fnil .AppleSystemUIFont;}\\f0\\fs22\\qc " + "\\par\n".join(out) + "}"


def main():
    binary = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "target", "neodisk-r1", "r11-build", "release", "NeoDisk")
    name, version, maker = brand("NAME"), brand("VERSION"), brand("MAKER")
    base = "SquirrelDisk " + re.search(r'^version = "([^"]+)"', read("Cargo.toml"), re.M).group(1)
    upstream = f"SquirrelDisk © 2023–{datetime.date.today().year} Adileo Barone"
    credits = {
        "en": [maker, "", "See and clean up what fills your disk.", "",
               f"A modified version of {base} (2026).", SOURCE, "",
               "Free software under the GNU AGPL 3.0, without warranty. The license is inside the app."],
        "zh-Hans": [maker, "", "看清是什么占用了磁盘空间，并安全清理。", "",
                    f"基于 {base} 修改（2026 年）。", SOURCE, "",
                    "自由软件，GNU AGPL 3.0 许可证，不附带任何担保。许可证全文在应用内。"],
    }
    info = {
        "CFBundleName": name,
        "CFBundleDisplayName": name,
        "CFBundleExecutable": name,
        "CFBundleIdentifier": BUNDLE_ID,
        "CFBundleShortVersionString": version,
        "CFBundleVersion": version.lstrip("R") + ".0",
        "CFBundleIconFile": name,
        "CFBundlePackageType": "APPL",
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundleDevelopmentRegion": "en",
        "CFBundleLocalizations": list(credits),
        "NSHumanReadableCopyright": upstream,
        "LSMinimumSystemVersion": "11.0",
        "LSApplicationCategoryType": "public.app-category.utilities",
        "NSHighResolutionCapable": True,
    }
    if os.path.exists(APP):
        shutil.rmtree(APP)  # our own output; a running copy keeps its files
    contents = os.path.join(APP, "Contents")
    resources = os.path.join(contents, "Resources")
    os.makedirs(os.path.join(contents, "MacOS"))
    os.makedirs(resources)
    shutil.copy2(binary, os.path.join(contents, "MacOS", name))
    shutil.copy2(os.path.join(ROOT, "assets", "icon", "NeoDisk.icns"), os.path.join(resources, name + ".icns"))
    shutil.copy2(os.path.join(ROOT, "LICENSE"), os.path.join(resources, "LICENSE.txt"))
    for lang, lines in credits.items():
        os.makedirs(os.path.join(resources, lang + ".lproj"))
        with open(os.path.join(resources, lang + ".lproj", "Credits.rtf"), "w", encoding="ascii") as f:
            f.write(rtf(lines))
    with open(os.path.join(contents, "Info.plist"), "wb") as f:
        plistlib.dump(info, f, sort_keys=False)
    subprocess.run(["codesign", "--force", "--sign", "-", APP], check=True)
    subprocess.run(["codesign", "--verify", "--strict", "--verbose=1", APP], check=True)
    print(APP)


if __name__ == "__main__":
    main()
