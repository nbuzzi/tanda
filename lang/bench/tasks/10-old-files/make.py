import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import codecs

from taskkit import NOUNS, make_main, rng_for, write_tree


def files(name="Acme.Core"):
    """The project, where the namespace has this name."""
    rng = rng_for("10")
    tree = {}

    def save(path, text, encoding="utf-8", bom=b"", crlf=True):
        tree[path] = bom + (text.replace("\n", "\r\n") if crlf else text).encode(encoding)

    for number in range(90):
        noun = rng.choice(NOUNS).capitalize()
        uses = [f"using {name};", f"using {name}.Data;", "using Acme.CoreTools;", "using System;"]
        text = "\n".join(rng.sample(uses, rng.randrange(1, 4))) + "\n\n"
        text += rng.choice([f"namespace {name}.{noun}s", f"namespace {name}", "namespace Acme.Web"]) + "\n{\n"
        text += f"    // {rng.choice(['Größe', 'Año', 'Café'])}: see {name}.Data\n" if number % 4 == 0 else ""
        text += f"    public class {noun}{number}\n    {{\n        public {name}.Data.Id Id {{ get; set; }}\n"
        text += f"        public string Tool = \"Acme.CoreTools.{noun}\";\n    }}\n}}" + ("" if number % 7 == 0 else "\n")
        bom = codecs.BOM_UTF8 if number % 3 != 0 else b""
        save(f"src/{noun}s/{noun}{number}.cs", text, bom=bom, crlf=number % 5 != 0)
    for language in ["en", "de"]:
        text = f"// {name}, {'texts' if language == 'en' else 'Texte für die Oberfläche'}\nTITLE \"{name} {language}\"\nTOOLS \"Acme.CoreTools\"\n"
        save(f"res/app.{language}.rc", text, "utf-16-le", codecs.BOM_UTF16_LE)
    save("docs/overview.txt", f"Übersicht\n\n{name} enthält die Grundlagen, größer als früher.\n", "cp1252")
    save("Acme.sln", f"Project = \"{name}\", \"src\"\nProject = \"Acme.CoreTools\", \"tools\"\n", bom=codecs.BOM_UTF8)
    return tree


if __name__ == "__main__":
    make_main(lambda root: write_tree(root, files()))
