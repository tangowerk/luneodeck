# H001 – Zustand und Herkunft für luneodeck-Tasten

| | |
|---|---|
| Von | luneodeck (Stream-Deck-Daemon) |
| An | luneo-Entwicklung |
| Stand | 2026-12-12, Fassung 1, gegen luneo main 306740e |
| Status | Umgesetzt: luneo 66e225f (`state/1`, `state.*`, `origin`); luneodeck nutzt es seit P4b (Agent-, Erlauben-, Ablehnen-Taste, `origin = "luneodeck"`, Diktat-Taste folgt `state.dictation`) |

## Ausgangslage

luneodeck 0.3 (in Arbeit) spricht luneo über dessen Socket an, ohne luneo-Crates (GPL-3 vs. MIT),
zur Laufzeit gefunden (`$XDG_RUNTIME_DIR/luneo-$WAYLAND_DISPLAY.sock`, ohne `WAYLAND_DISPLAY` der
neueste `luneo-*.sock`). Schon nutzbar und umgesetzt:

- Tasten **Nicht stören** (`notify.dnd`), **Aufnahme** (`capture.start {mode: "record", target}`
  / `capture.stop`), **Diktat** (`dictate.start` / `dictate.stop`) und **beliebige Aktion**
  (`action.run` mit Name und Parametern aus dem Profil).
- Zustand der Tasten aus `introspect` (`config.effective.notify.dnd`, `capture.recording`,
  `dictation.recording`), neu gelesen beim Verbinden, nach jedem Tastendruck und auf die Events
  `config` und `capture` (eine `subscribe`-Verbindung, solange luneo läuft; sonst wartet
  luneodeck per inotify auf den Socket, kein Polling).

Was fehlt, lässt sich ohne Polling nicht lösen:

1. **Wartende Agenten**: keine Events zu `agents` (Fragen, Phasen). Das Deck soll eine offene
   Berechtigungsfrage zeigen (Projekt, Werkzeug, Ziel) und auf zwei Tasten **Erlauben** /
   **Ablehnen** anbieten (`session.answer {pid, allow}` gibt es schon).
2. **Diktat**: kein Event, wenn das Diktat von selbst endet (Stille, Loslassen, Abbruch im
   Panel); die Taste bleibt dann rot bis zum nächsten Tastendruck.
3. **Herkunft**: Aktionen vom Deck landen ohne Quelle im Journal; ein Undo am Desktop nimmt sie
   zurück wie eigene, und luneo kann sie nicht als „vom Deck“ zeigen.

## Wunsch

Möglichst deckungsgleich mit der Companion-Übergabe (luneo-companion H001, `state/1`), damit
luneo es nur einmal baut:

1. **Methode `state`** (Schema `state/1`), davon braucht luneodeck die Bereiche
   - `agents`: `asks [{session, pid, project, tool, target, since}]`, `sessions [{pid, project,
     phase, since}]` (`pid` zusätzlich zur Companion-Fassung, weil `session.answer` ihn will)
   - `notify`: `{dnd, live}`
   - `capture`: `{recording, since}`
   - **neu** `dictation`: `{recording, since}`
2. **Events `state.<bereich>`** mit dem ganzen Bereich, entprellt ≥ 250 ms, mindestens für
   `agents`, `notify`, `capture`, `dictation`.
3. **`origin`** für `action.run` (und `undo {origin}`), wie in der Companion-Übergabe; luneodeck
   setzt `origin = "luneodeck"`.

Damit liest luneodeck den Zustand aus `state` statt aus `introspect` (kleiner, stabiles Schema)
und reagiert auf `state.*`.

## Was luneodeck damit macht

- Taste „Agent“: zeigt die älteste offene Frage (Projekt, Werkzeug); zwei Tasten daneben
  Erlauben/Ablehnen, solange eine Frage offen ist (sonst leer oder die Seite davor). Ohne
  offene Frage zeigt die Taste die Zahl arbeitender Sitzungen.
- Diktat-Taste geht aus, sobald luneo das Diktat beendet.
- `origin = "luneodeck"` bei jeder Aktion.

## Akzeptanzkriterien

1. Eine neue Berechtigungsfrage von Claude Code kommt als `state.agents` in < 500 ms beim
   Abonnenten an; nach `session.answer` (oder Antwort im Panel) ein weiteres `state.agents` ohne
   die Frage.
2. Ein von selbst endendes Diktat sendet `state.dictation` mit `recording: null`.
3. `action.run {…, origin: "luneodeck"}` steht mit dieser Quelle im Journal; `undo` ohne `origin`
   verhält sich wie heute.
4. Ohne Abonnenten keine zusätzlichen Leerlaufkosten in luneod.

## Was luneodeck parallel macht

- Erkennt `state` per `ping`/Methodenaufruf: gibt es ihn, nutzt luneodeck ihn und `state.*`;
  sonst bleibt es bei `introspect` und den Events `config`/`capture` wie heute.
- Agent-Tasten erst, wenn `state.agents` da ist (vorher nicht im Katalog angeboten).
