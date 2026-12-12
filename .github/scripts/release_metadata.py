"""Validate release identity and render the matching AppStream notes."""

import argparse
import os
from pathlib import Path
import re
import tomllib
import xml.etree.ElementTree as ET


TAG = re.compile(r"v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:-(alpha|beta|rc)\.(0|[1-9][0-9]*))?")
LANG = "{http://www.w3.org/XML/1998/namespace}lang"


def metadata(root, tag):
    if not TAG.fullmatch(tag):
        raise ValueError("Expected vMAJOR.MINOR.PATCH[-alpha.N|-beta.N|-rc.N], without leading zeros")
    version = tag[1:]
    for manifest in ("Cargo.toml", "engine/Cargo.toml"):
        actual = tomllib.loads((root / manifest).read_text())["package"]["version"]
        if actual != version:
            raise ValueError(f"{manifest}: {actual!r} differs from tag version {version!r}")
    lock = tomllib.loads((root / "Cargo.lock").read_text())
    for name in ("drivesync", "drivesync-engine"):
        packages = [p for p in lock["package"] if p["name"] == name and "source" not in p]
        if len(packages) != 1 or packages[0]["version"] != version:
            raise ValueError(f"Cargo.lock: inconsistent version for {name}")
    component = ET.parse(root / "data/com.rtosta.DriveSync.metainfo.xml").getroot()
    devel = ET.parse(root / "data/com.rtosta.DriveSync.Devel.metainfo.xml").getroot()
    if component.findtext("id") != "com.rtosta.DriveSync" or devel.findtext("id") != "com.rtosta.DriveSync.Devel":
        raise ValueError("MetaInfo must preserve Production and Devel application IDs")
    for field in ("name", "summary", "description", "project_license", "developer", "url", "releases"):
        if [ET.tostring(node) for node in devel.findall(field)] != [
            ET.tostring(node) for node in component.findall(field)
        ]:
            raise ValueError(f"Production and Devel MetaInfo differ in {field}")
    releases = component.findall("releases/release")
    matches = [r for r in releases if r.get("version") == version]
    if len(matches) != 1 or not releases or releases[0] is not matches[0]:
        raise ValueError("MetaInfo must have exactly one matching release, listed first")
    description = matches[0].find("description")
    if description is None:
        raise ValueError("Matching MetaInfo release has no description")
    lines = []
    for node in description:
        if LANG in node.attrib:
            continue
        if node.tag == "p":
            lines.extend(["".join(node.itertext()).strip(), ""])
        elif node.tag in ("ul", "ol"):
            for index, item in enumerate(node.findall("li"), 1):
                if LANG not in item.attrib:
                    prefix = "-" if node.tag == "ul" else f"{index}."
                    lines.append(f"{prefix} {''.join(item.itertext()).strip()}")
            lines.append("")
        else:
            raise ValueError(f"Unsupported release note element: {node.tag}")
    notes = "\n".join(lines).strip()
    if not notes:
        raise ValueError("Matching MetaInfo release has no default-language notes")
    return version, "-" in version, notes + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tag")
    parser.add_argument("--notes", type=Path, required=True)
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    try:
        version, prerelease, notes = metadata(root, args.tag)
    except (ValueError, ET.ParseError) as error:
        parser.exit(1, f"Release validation failed: {error}\n")
    args.notes.write_text(notes)
    output = f"version={version}\nprerelease={str(prerelease).lower()}\n"
    if os.environ.get("GITHUB_OUTPUT"):
        with open(os.environ["GITHUB_OUTPUT"], "a") as stream:
            stream.write(output)
    print(output, end="")


if __name__ == "__main__":
    main()
