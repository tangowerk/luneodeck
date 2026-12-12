# H002 – Stream Deck in luneos Setup und MCP

| | |
|---|---|
| Von | luneodeck (Stream-Deck-Daemon) |
| An | luneo-Entwicklung |
| Stand | 2026-12-12, Fassung 1, gegen luneo main e1a1e9b |
| Status | Vorschlag; Einplanung entscheidet der Nutzer |

## Ausgangslage

luneodeck läuft als eigener Dienst (`luneodeck.service`) mit Socket
`$XDG_RUNTIME_DIR/luneodeck/luneodeck.sock`, JSON-Lines, IPC v2 (`docs/ipc.md` im
luneodeck-Repo). luneo hat heute nichts zum Deck (`docs/shell-inventory.md`: „Stream Deck …
gone / later“). Lizenz: luneodeck ist MIT, luneo GPL-3; luneo spricht nur den Socket, bindet
keine luneodeck-Crates ein. Alles hier ist optional: ohne Socket zeigt luneo nichts davon.

Was der Socket schon kann (alles umgesetzt, live geprüft):

| Befehl | Zweck für luneo |
|---|---|
| `status` / `subscribe` | Gerät (`device`, `serial`, `connected`), Profil, Seite, Ordner, Helligkeit; Events `device_connected`, `device_disconnected`, `profile_changed`, `config_changed` mit vollem Status |
| `preview {profile, page\|folder}` | PNGs aller Tasten und Strip-Segmente der Seite, `columns` für das Raster |
| `get_config {profile?}` | Profile mit allen Slots, `problems` (was `luneodeck check` meldet), `error` |
| `list_actions` | Katalog: `id`, `label`, `icon`, `slot`, `params`, `available` |
| `set_slot {profile, page\|folder, kind, index, binding}` | eine Taste/einen Regler belegen oder leeren, schreibt die Profildatei, lehnt neue Probleme ab |
| `set_profile`, `set_page`, `set_brightness` | Laufzeit, Dateien bleiben unverändert |

## Wunsch 1 – Setup → Stream Deck

Eine Seite im Setup, nur sichtbar, solange der Socket da ist (inotify auf das Verzeichnis,
kein Polling; luneodeck macht es bei luneos Socket genauso).

- Kopf: Modell und Seriennummer, „nicht verbunden“ grau.
- Zeilen mit ‹ › wie auf den anderen Setup-Seiten: **Profil** (`set_profile`), **Seite**
  (`set_page`), **Helligkeit** (`set_brightness`, 0–100 in Zehnern).
- **Vorschau** der aktuellen Seite als Raster (`preview`, `columns` Tasten je Zeile, darunter
  die Strip-Segmente), neu bei jedem `profile_changed`/`config_changed`.
- **Probleme** aus `get_config` als Liste (z. B. „unbekannte Action system.theme“), leer =
  keine Zeile.
- Knopf **Editor öffnen**: startet `luneodeck-editor.desktop` (App-ID `luneodeck-editor`).

Belegen von Tasten bleibt im Editor; die Setup-Seite zeigt und schaltet nur.

## Wunsch 2 – MCP-Gruppe `deck`

Eine Werkzeuggruppe wie die übrigen (`op` plus Parameter), nur angeboten, solange der Socket
da ist. luneod reicht die Aufrufe an den Socket durch.

| op | Socket | Klasse |
|---|---|---|
| `status` | `status` | lesend |
| `config` | `get_config` | lesend |
| `actions` | `list_actions` | lesend |
| `preview` | `preview` → Bilder als Bildinhalt | lesend |
| `set_slot` | `set_slot` | umkehrbar: luneod liest vorher den Slot aus `get_config` und legt als Umkehrung `set_slot` mit der alten Belegung (oder `null`) ins Journal |
| `profile`, `page`, `brightness` | `set_profile`, `set_page`, `set_brightness` | umkehrbar (Umkehrung aus dem Status davor) |

Damit kann ein Agent z. B. „leg mir Nicht stören auf Taste 3“ selbst erledigen und das Ergebnis
per `preview` ansehen; `luneo undo` nimmt es zurück.

## Akzeptanzkriterien

1. Ohne luneodeck (kein Socket) weder Setup-Seite noch `deck`-Gruppe, keine Kosten im Leerlauf.
2. Startet luneodeck, erscheinen beide ohne Neustart von luneod; endet es, verschwinden sie.
3. Deck ab- und anstecken ändert den Kopf der Setup-Seite in < 1 s (Event, kein Polling).
4. `deck` `set_slot` belegt eine Taste, die Vorschau zeigt sie, `luneo undo` stellt die alte
   Belegung wieder her (auch eine leere).
5. Ein von luneodeck abgelehntes `set_slot` (unbekannte Action) kommt als Fehler mit dessen
   Text beim Agenten an, das Journal bleibt unverändert.

## Was luneodeck parallel macht

- Schon erledigt: `preview` nennt `columns`, `status.device` ist dokumentiert (luneodeck
  6cbeb08).
- Hält IPC v2 stabil; neue Felder nur additiv. Fehlt etwas, kommt es als neue Übergabe.
- Unabhängig davon offen: H001 (Zustand und Herkunft); luneo hat `state/1` mit 08802ea wieder
  entfernt, die Agent-Tasten auf dem Deck warten weiter darauf.
