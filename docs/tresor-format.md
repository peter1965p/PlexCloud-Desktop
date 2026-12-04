# PlexCloud Tresor-Format, Version 1

Stand: Server-Sperren live, Desktop-Bereich „Tresor“ ab 0.3.0, nicht extern geprüft. Nicht damit werben.

## Schlüssel
- Tresorschlüssel: 32 Zufallsbytes. Tresor-Kennung: 16 Zufallsbytes.
- Kennwortschlüssel: Argon2id (v0x13), 64 MiB, t=3, p=1, Salz 16 Byte. Zulässig beim Lesen: 19 MiB–1 GiB, t 2–16, p 1–8.
- Wiederherstellungsschlüssel: 32 Zufallsbytes + die ersten 2 Bytes von SHA-256 darüber, Crockford-Base32 in Vierergruppen.
- Einpacken: AES-256-GCM, Ausgabe `nonce(12) || geheimtext || tag(16)`,
  AAD `"plexcloud-tresor-v1 " || "password"|"recovery" || kennung`.
- Unterschlüssel: HKDF-SHA256(salt = Kennung, ikm = Tresorschlüssel, info = `"files"` bzw. `"names"`).

## Schlüsseldatei (JSON, liegt beim Server)
`version, vault_id, kdf{m_kib,t,p}, salt, by_password, by_recovery` (Bytes als Base64).

## Datei
| Feld | Bytes |
|---|---|
| `PXTR` | 4 |
| Version = 1 | 1 |
| Blockgröße, big endian (Standard 1 MiB, zulässig 1 KiB–4 MiB) | 4 |
| Datei-ID (Zufall) | 16 |
| Dateischlüssel, eingepackt mit Unterschlüssel `files`, AAD = erste 25 Bytes `||` Kennung | 60 |
| Blöcke: je `geheimtext || tag`, ohne AAD | … |

Nonce je Block: 3 Nullbytes, Blocknummer (u64 big endian), 1 Byte „letzter Block“ (0/1).
Eine leere Datei hat genau einen leeren letzten Block. Jede Datei und Version bekommt einen neuen Dateischlüssel.

## Namen
UTF-8, mit Nullbytes auf das nächste Vielfache von 32 aufgefüllt (immer mindestens eines), eingepackt mit
Unterschlüssel `names`, AAD `name`, Base64url ohne Polster. Nach dem Entschlüsseln sind `.`, `..`, `/`, `\` verboten.

## Was der Server weiterhin sieht
Anzahl, Größe (bis auf wenige Bytes genau), Zeitpunkte, Ordneraufbau, Konto, IP.

## Grenzen
- Der Server kann Dateien löschen, ältere Versionen zurückgeben oder verschlüsselte Namen zwischen Einträgen tauschen.
- Er sieht nie Kennwort oder Schlüssel; ein schwaches Kennwort lässt sich aber offline raten.

## Erledigt in Schritt 2 (Server: Schlüsseldatei am Tresor-Ordner, Namen bis 512 Zeichen) · offen: Kennwortwechsel in der App, Android
- Entschlüsseln immer in eine Temp-Datei, erst nach Erfolg umbenennen.

Testdaten: `src-tauri/testdata/tresor/v1.json` (Klartext der Datei: Byte i = i mod 251).
