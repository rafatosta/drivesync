"""Check the gettext catalog and locale fallback without starting the application."""

import ast
import gettext
import os
import re
from pathlib import Path
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[2]
CATALOG = ROOT / "po" / "pt_BR.po"


def read_messages(path):
    """Read PO fields, including multiline messages and indexed plural forms."""
    messages = []
    fields = {}
    current = None
    for line in path.read_text().splitlines():
        match = re.fullmatch(r'(msgctxt|msgid_plural|msgid|msgstr(?:\[\d+\])?) (".*")', line)
        if match:
            current = match[1]
            if current in ("msgctxt", "msgid") and "msgid" in fields:
                messages.append(fields)
                fields = {}
            fields[current] = ast.literal_eval(match[2])
        elif line.startswith('"') and current:
            fields[current] += ast.literal_eval(line)
    if fields:
        messages.append(fields)
    return {(message.get("msgctxt", "") + "\x04" if "msgctxt" in message else "")
            + message["msgid"]: message for message in messages if message.get("msgid")}


class InternationalizationTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.catalog = read_messages(CATALOG)
        sources = sorted(str(path.relative_to(ROOT)) for path in (ROOT / "src").rglob("*.rs"))
        cls.extracted = {}
        with tempfile.TemporaryDirectory() as directory:
            for mode in ("marked", "all"):
                template = Path(directory) / (mode + ".pot")
                command = ["xgettext", "--language=Rust", "--from-code=UTF-8",
                           "--keyword=gettext", "--keyword=ngettext:1,2",
                           "--output", str(template)]
                if mode == "all":
                    command.append("--extract-all")
                subprocess.run(command + sources, cwd=ROOT, check=True, capture_output=True, text=True)
                cls.extracted[mode] = read_messages(template)

    def test_catalog_covers_marked_messages(self):
        self.assertFalse(self.extracted["marked"].keys() - self.catalog.keys())
        for message, fields in self.extracted["marked"].items():
            with self.subTest(message=message):
                self.assertEqual(fields.get("msgid_plural"),
                                 self.catalog[message].get("msgid_plural"))

    def test_catalog_has_no_unreferenced_messages(self):
        # Include all Rust literals: match arms and presentation tables are also
        # passed to gettext indirectly. Marked-call extraction alone misses them.
        self.assertFalse(self.catalog.keys() - self.extracted["all"].keys())

    def test_translations_preserve_placeholders_and_plural_forms(self):
        for message, fields in self.catalog.items():
            plural = fields.get("msgid_plural")
            keys = ("msgstr[0]", "msgstr[1]") if plural else ("msgstr",)
            for key in keys:
                with self.subTest(message=message, form=key):
                    translated = fields.get(key, "")
                    self.assertTrue(translated)
                    source = plural if key == "msgstr[1]" else fields["msgid"]
                    self.assertEqual(sorted(re.findall(r"\{[^{}]*\}", source)),
                                     sorted(re.findall(r"\{[^{}]*\}", translated)))

    def test_reader_keeps_contexts_and_multiline_plurals_separate(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "sample.po"
            path.write_text(
                'msgid "First"\nmsgstr "Primeiro"\n'
                'msgctxt "Action"\nmsgid "Open"\nmsgstr "Abrir"\n'
                'msgid "{count} item"\nmsgid_plural "{count} items"\n'
                'msgstr[0] "{count} "\n"item"\nmsgstr[1] "{count} itens"\n'
            )
            messages = read_messages(path)
            self.assertEqual(set(messages), {"First", "Action\x04Open", "{count} item"})
            self.assertEqual(messages["{count} item"]["msgstr[0]"], "{count} item")
            self.assertEqual(messages["{count} item"]["msgstr[1]"], "{count} itens")

    def test_compiled_catalog_and_english_fallback(self):
        with tempfile.TemporaryDirectory() as directory:
            destination = Path(directory) / "pt_BR" / "LC_MESSAGES" / "drivesync.mo"
            destination.parent.mkdir(parents=True)
            subprocess.run(["msgfmt", "--check", "-o", str(destination), str(CATALOG)],
                           check=True)
            # These labels are selected in Rust presentation tables before gettext.
            with destination.open("rb") as stream:
                translations = gettext.GNUTranslations(stream)
            for original, expected in (
                ("Synchronized", "Sincronizado"),
                ("Synchronization pending", "Sincronização pendente"),
                ("Attention required", "Atenção necessária"),
                ("Moved", "Movido"),
                ("Download confirmed.", "Download confirmado."),
            ):
                self.assertEqual(translations.gettext(original), expected)
            self.assertEqual(translations.ngettext("{count} minute ago", "{count} minutes ago", 1),
                             "há {count} minuto")
            self.assertEqual(translations.ngettext("{count} minute ago", "{count} minutes ago", 2),
                             "há {count} minutos")
            env = os.environ.copy()
            env.update(LC_ALL="pt_BR.UTF-8", TEXTDOMAINDIR=directory)
            for language, expected in (
                ("pt_BR", "Boas-vindas ao DriveSync"),
                ("en", "Welcome to DriveSync"),
                ("fr", "Welcome to DriveSync"),
            ):
                env["LANGUAGE"] = language
                result = subprocess.run(
                    ["gettext", "drivesync", "Welcome to DriveSync"],
                    env=env, check=True, capture_output=True, text=True,
                )
                self.assertEqual(result.stdout, expected)


if __name__ == "__main__":
    unittest.main()
