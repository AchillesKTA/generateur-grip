# -*- coding: utf-8 -*-
"""Write plugin.json for Générateur de grip and pack the plugin folder `dev/` (and a zip)."""
import json
import os
import shutil
import sys
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

ID = "generateur-grip"
NAME = "Générateur de grip"
VERSION = "0.2.6"
HERE = Path(__file__).resolve().parent
COMPONENT = Path(os.environ["TEMP"]) / "generateur-grip-component.wasm"

grip = {
    "name": "grip",
    "effect": "edit",
    "dialog_hook": False,
    "slots": [
        {"kind": "ribbon", "name": "Model", "label": NAME},
        {"kind": "menu", "name": NAME},
    ],
    "input_schema": {
        "type": "object",
        "title": NAME,
        "x-solidcraft-field-order": "declared",
        "x-solidcraft-sections": "collapsible",
        # Live preview redraws/scrolls the form on every edit (and failures jump the scroll).
        "x-solidcraft-preview": False,
        "description": (
            "Motif antidérapant sur une face plane ou cylindrique (détecté auto). "
            "Les sections se replient ; la carte défile si besoin."
        ),
        "required": ["face"],
        "properties": {
            "face": {
                "type": "array",
                "title": "Face",
                "description": "Une seule face du corps à modifier (plane ou cylindre).",
                "minItems": 1,
                "maxItems": 1,
                "x-solidcraft-selection": {"version": 1, "accept": ["face"]},
                "x-solidcraft-section": "Face",
            },
            "mode": {
                "type": "string",
                "title": "Mode",
                "default": "creux",
                "oneOf": [
                    {"const": "relief", "title": "relief"},
                    {"const": "creux", "title": "creux"},
                ],
            },
            "profondeur": {
                "type": "number",
                "title": "Profondeur / hauteur (mm)",
                "default": 0.4,
                "minimum": 0.05,
                "maximum": 3,
            },
            "fusion": {
                "type": "boolean",
                "title": "Fusionner avec le corps",
                "description": (
                    "Joint le motif au corps de la face choisie. "
                    "Décoche (relief) pour garder des corps séparés."
                ),
                "default": True,
            },
            "motif": {
                "type": "string",
                "title": "Motif",
                "default": "carres",
                "oneOf": [
                    {"const": "carres", "title": "carrés"},
                    {"const": "ronds", "title": "ronds"},
                    {"const": "traits_v", "title": "traits verticaux"},
                    {"const": "traits_h", "title": "traits horizontaux"},
                ],
                "x-solidcraft-section": "Motif",
            },
            "lignes": {
                "type": "number",
                "title": "Nombre de lignes",
                "description": "Sur un cylindre : rangées en hauteur. Sur un plan : lignes.",
                "default": 5,
                "minimum": 1,
                "maximum": 20,
            },
            "colonnes": {
                "type": "number",
                "title": "Nombre de colonnes",
                "description": "Sur un cylindre : autour à parts égales (360°). Sur un plan : colonnes.",
                "default": 5,
                "minimum": 1,
                "maximum": 20,
            },
            "zone": {
                "type": "string",
                "title": "Zone",
                "default": "toute",
                "oneOf": [
                    {"const": "toute", "title": "toute la face"},
                    {"const": "dediee", "title": "zone dédiée (bientôt)"},
                ],
                "x-solidcraft-section": "Options",
                "x-solidcraft-section-open": False,
            },
            "marge": {
                "type": "number",
                "title": "Marge au bord (mm)",
                "description": "Distance libre entre le motif et le bord de la face.",
                "default": 1,
                "minimum": 0,
                "maximum": 20,
                "x-solidcraft-visible-when": {"field": "zone", "eq": "toute"},
            },
        },
    },
}

manifest = {
    "id": ID,
    "name": NAME,
    "version": VERSION,
    "description": "Motif de grip (carrés, ronds, traits) en relief ou en creux sur face plane ou cylindre.",
    "capabilities": ["commands@0.1", "dialog@0.1"],
    "runtime": {
        "module": f"{ID}.wasm",
        "commands": [
            "document.inspect",
            "document.metadata",
            "model.faces",
            "sketch.create",
            "sketch.inspect",
            "sketch.rectangle.two_point",
            "sketch.circle.center",
            "sketch.delete",
            "sketch.finish",
            "solid.emboss",
            "solid.combine",
            "browser.visibility",
        ],
        "entries": [grip],
        "limits": {"fuel": 2000000000, "memory_mib": 64, "deadline_ms": 30000},
    },
}

dev = HERE / "dev" / ID
dev.mkdir(parents=True, exist_ok=True)
(dev / "plugin.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
shutil.copyfile(COMPONENT, dev / f"{ID}.wasm")
zip_path = HERE.parent / "paquets" / f"{ID}-{VERSION}.zip"
zip_path.parent.mkdir(parents=True, exist_ok=True)
with ZipFile(zip_path, "w", compression=ZIP_DEFLATED) as archive:
    archive.write(dev / "plugin.json", "plugin.json")
    archive.write(dev / f"{ID}.wasm", f"{ID}.wasm")
if "--quiet" not in sys.argv:
    print("dev", dev, "zip", zip_path)
