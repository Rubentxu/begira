#!/usr/bin/env python3
"""Lector independiente de la salida JSONL de `begira acp` (DoD BEG-085).

Lee stdin (una entrada JSON por línea, tal como la emite el cliente),
la relee con el `json` de la biblioteca estándar —un parser ajeno al
de Begira— y escribe un único JSON en stdout:

  {"duplicates": [...], "entries": [...]}

`duplicates` recoge toda clave repetida en cualquier objeto (vía
`object_pairs_hook`, que ve los pares antes de que un dict los
pise). `entries` resume por línea las etiquetas que importan:
`seq`/`class`/`kind`, `tool_kind` si viene, y —de la negociación
anidada o del nivel superior— `external_declaration`,
`capability_verification`, `observer_scope`, `strict_observer`,
`observer_basis` y `observer_limit` cuando están presentes.
"""

import collections
import json
import sys

LABEL_FIELDS = (
    "external_declaration",
    "capability_verification",
    "observer_scope",
    "strict_observer",
    "observer_basis",
    "observer_limit",
)


def main():
    duplicates = []
    entries = []
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue

        def hook(pairs):
            keys = [k for k, _ in pairs]
            for key, count in collections.Counter(keys).items():
                if count > 1:
                    duplicates.append(key)
            return dict(pairs)

        obj = json.loads(line, object_pairs_hook=hook)
        entry = {
            "seq": obj.get("seq"),
            "class": obj.get("class"),
            "kind": obj.get("kind"),
        }
        if "tool_kind" in obj:
            entry["tool_kind"] = obj["tool_kind"]
        nested = obj.get("negotiation")
        labels = nested if isinstance(nested, dict) else obj
        for field in LABEL_FIELDS:
            if field in labels:
                entry[field] = labels[field]
        entries.append(entry)
    print(json.dumps({"duplicates": duplicates, "entries": entries}))


if __name__ == "__main__":
    main()
