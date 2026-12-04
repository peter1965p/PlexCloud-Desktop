//! Tresor-Ordner: Ende-zu-Ende-Verschlüsselung auf dem Gerät. Format: docs/tresor-format.md
//! Reine Funktionen ohne Netz und Oberfläche; Android muss dieselben Testdaten (testdata/tresor) lesen können.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use anyhow::{anyhow, bail, ensure, Context, Result};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD as B64URL};
use base64::Engine as _;
use hkdf::Hkdf;
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use zeroize::Zeroizing;

pub type Key = Zeroizing<[u8; 32]>;

pub const BLOCK_SIZE: u32 = 1 << 20;
const MIN_BLOCK: u32 = 1 << 10;
const MAX_BLOCK: u32 = 4 << 20;
const MAGIC: &[u8; 4] = b"PXTR";
const VERSION: u8 = 1;
const TAG: usize = 16;
/// magic 4 | version 1 | blockgröße 4 | datei-id 16 | nonce 12 | eingepackter Dateischlüssel 48
pub const HEADER_LEN: usize = 85;
const NAME_PAD: usize = 32;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct KdfParams {
    pub m_kib: u32,
    pub t: u32,
    pub p: u32,
}

impl Default for KdfParams {
    fn default() -> Self {
        Self { m_kib: 64 * 1024, t: 3, p: 1 }
    }
}

impl KdfParams {
    /// Die Schlüsseldatei liegt beim Server: zu schwache oder absurd teure Werte werden abgelehnt.
    fn check(&self) -> Result<()> {
        ensure!((19 * 1024..=1024 * 1024).contains(&self.m_kib) && (2..=16).contains(&self.t) && (1..=8).contains(&self.p), "unzulässige Argon2-Werte");
        Ok(())
    }
}

/// Liegt beim Server. Enthält nichts, womit man ohne Kennwort oder Wiederherstellungsschlüssel etwas lesen könnte.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct KeyFile {
    pub version: u8,
    pub vault_id: String,
    pub kdf: KdfParams,
    pub salt: String,
    pub by_password: String,
    pub by_recovery: String,
}

/// Geöffneter Tresor (nur im Speicher)
pub struct Vault {
    id: [u8; 16],
    key: Key,
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    OsRng.fill_bytes(&mut b);
    b
}

fn cipher(key: &[u8; 32]) -> Aes256Gcm {
    Aes256Gcm::new(key.into())
}

fn encrypt(key: &[u8; 32], nonce: &[u8; 12], msg: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
    cipher(key).encrypt(Nonce::from_slice(nonce), Payload { msg, aad }).map_err(|_| anyhow!("Verschlüsseln fehlgeschlagen"))
}

fn decrypt(key: &[u8; 32], nonce: &[u8], msg: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
    cipher(key).decrypt(Nonce::from_slice(nonce), Payload { msg, aad }).map_err(|_| anyhow!("falscher Schlüssel oder Daten verändert"))
}

/// nonce (12) | Geheimtext mit Prüfsumme
fn seal(key: &[u8; 32], msg: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
    let nonce: [u8; 12] = random();
    Ok([nonce.to_vec(), encrypt(key, &nonce, msg, aad)?].concat())
}

fn open(key: &[u8; 32], sealed: &[u8], aad: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    ensure!(sealed.len() >= 12 + TAG, "Daten zu kurz");
    Ok(Zeroizing::new(decrypt(key, &sealed[..12], &sealed[12..], aad)?))
}

fn to_key(b: &[u8]) -> Result<Key> {
    Ok(Zeroizing::new(b.try_into().context("falsche Schlüssellänge")?))
}

fn password_key(password: &str, salt: &[u8], kdf: KdfParams) -> Result<Key> {
    kdf.check()?;
    let params = Params::new(kdf.m_kib, kdf.t, kdf.p, Some(32)).map_err(|e| anyhow!("Argon2: {e}"))?;
    let mut out: Key = Zeroizing::new([0; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, out.as_mut())
        .map_err(|e| anyhow!("Argon2: {e}"))?;
    Ok(out)
}

fn wrap_aad(kind: &str, vault_id: &[u8; 16]) -> Vec<u8> {
    [b"plexcloud-tresor-v1 ".as_slice(), kind.as_bytes(), vault_id].concat()
}

// ---- Wiederherstellungsschlüssel: 32 Zufallsbytes + 2 Prüfbytes, Crockford-Base32 in Vierergruppen ----

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

fn recovery_text(key: &[u8; 32]) -> String {
    let data = Zeroizing::new([key.as_slice(), &Sha256::digest(key)[..2]].concat());
    let (mut acc, mut bits, mut chars) = (0u32, 0, Vec::new());
    for &b in data.iter() {
        acc = (acc << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            chars.push(ALPHABET[(acc >> bits) as usize & 31] as char);
        }
    }
    if bits > 0 {
        chars.push(ALPHABET[(acc << (5 - bits)) as usize & 31] as char);
    }
    chars.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-")
}

/// Verzeiht Kleinschreibung, Leerzeichen, Bindestriche und die Verwechsler O/0, I/L/1
fn recovery_parse(text: &str) -> Result<Key> {
    let (mut acc, mut bits, mut data) = (0u32, 0, Zeroizing::new(Vec::new()));
    for c in text.chars().filter(|c| !c.is_whitespace() && *c != '-') {
        let c = match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        let v = ALPHABET.iter().position(|&a| a as char == c).context("unbekanntes Zeichen im Wiederherstellungsschlüssel")?;
        acc = ((acc << 5) | v as u32) & 0x1fff;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            data.push((acc >> bits) as u8);
        }
    }
    ensure!(data.len() == 34 && Sha256::digest(&data[..32])[..2] == data[32..], "Wiederherstellungsschlüssel ist unvollständig oder vertippt");
    to_key(&data[..32])
}

/// Neuer Tresor. Rückgabe: geöffneter Tresor, Schlüsseldatei, Wiederherstellungsschlüssel (nur jetzt sichtbar)
pub fn create(password: &str, kdf: KdfParams) -> Result<(Vault, KeyFile, Zeroizing<String>)> {
    let vault = Vault { id: random(), key: Zeroizing::new(random()) };
    let recovery: Key = Zeroizing::new(random());
    let mut file = KeyFile {
        version: VERSION,
        vault_id: B64.encode(vault.id),
        kdf,
        salt: String::new(),
        by_password: String::new(),
        by_recovery: B64.encode(seal(&recovery, vault.key.as_slice(), &wrap_aad("recovery", &vault.id))?),
    };
    vault.set_password(&mut file, password, kdf)?;
    Ok((vault, file, Zeroizing::new(recovery_text(&recovery))))
}

fn vault_id(file: &KeyFile) -> Result<[u8; 16]> {
    ensure!(file.version == VERSION, "unbekannte Tresor-Version {}", file.version);
    B64.decode(&file.vault_id)?.try_into().map_err(|_| anyhow!("Tresor-Kennung beschädigt"))
}

pub fn unlock(file: &KeyFile, password: &str) -> Result<Vault> {
    let id = vault_id(file)?;
    let kek = password_key(password, &B64.decode(&file.salt)?, file.kdf)?;
    let key = open(&kek, &B64.decode(&file.by_password)?, &wrap_aad("password", &id))?;
    Ok(Vault { id, key: to_key(&key)? })
}

pub fn unlock_with_recovery(file: &KeyFile, recovery: &str) -> Result<Vault> {
    let id = vault_id(file)?;
    let key = open(&*recovery_parse(recovery)?, &B64.decode(&file.by_recovery)?, &wrap_aad("recovery", &id))?;
    Ok(Vault { id, key: to_key(&key)? })
}

impl Vault {
    /// Kennwortwechsel: nur der Tresorschlüssel wird neu eingepackt, keine Datei muss neu hochgeladen werden
    pub fn set_password(&self, file: &mut KeyFile, password: &str, kdf: KdfParams) -> Result<()> {
        ensure!(password.chars().count() >= 10, "Das Tresor-Kennwort braucht mindestens 10 Zeichen");
        let salt: [u8; 16] = random();
        let kek = password_key(password, &salt, kdf)?;
        file.kdf = kdf;
        file.salt = B64.encode(salt);
        file.by_password = B64.encode(seal(&kek, self.key.as_slice(), &wrap_aad("password", &self.id))?);
        Ok(())
    }

    /// Inhalt des QR-Codes, mit dem ein Handy den Tresor übernimmt. Enthält den Tresorschlüssel selbst!
    pub fn pairing_code(&self) -> Zeroizing<String> {
        Zeroizing::new(format!("PXT1:{}:{}", B64.encode(self.id), B64.encode(self.key.as_slice())))
    }

    fn subkey(&self, label: &str) -> Key {
        let mut out: Key = Zeroizing::new([0; 32]);
        Hkdf::<Sha256>::new(Some(&self.id), self.key.as_slice()).expand(label.as_bytes(), out.as_mut()).expect("32 Bytes sind immer zulässig");
        out
    }

    /// Datei- oder Ordnername → Base64url. Länge wird auf 32er-Schritte aufgerundet.
    pub fn encrypt_name(&self, name: &str) -> Result<String> {
        ensure!(valid_name(name), "unzulässiger Name");
        let mut data = name.as_bytes().to_vec();
        let pad = NAME_PAD - data.len() % NAME_PAD;
        data.resize(data.len() + pad, 0);
        Ok(B64URL.encode(seal(&self.subkey("names"), &data, b"name")?))
    }

    pub fn decrypt_name(&self, enc: &str) -> Result<String> {
        let data = open(&self.subkey("names"), &B64URL.decode(enc)?, b"name")?;
        let end = data.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
        let name = String::from_utf8(data[..end].to_vec())?;
        // der Name landet im Dateisystem: nie einen Pfad durchlassen
        ensure!(valid_name(&name), "unzulässiger Name");
        Ok(name)
    }

    /// Jeder Aufruf erzeugt einen neuen Dateischlüssel (also auch jede neue Version)
    pub fn encrypt_file(&self, input: &mut impl Read, output: &mut impl Write) -> Result<()> {
        self.encrypt_blocks(BLOCK_SIZE, input, output)
    }

    fn encrypt_blocks(&self, block: u32, input: &mut impl Read, output: &mut impl Write) -> Result<()> {
        let file_key: Key = Zeroizing::new(random());
        let mut header = [MAGIC.as_slice(), &[VERSION], &block.to_be_bytes(), &random::<16>()].concat();
        let aad = [header.as_slice(), &self.id].concat();
        header.extend(seal(&self.subkey("files"), file_key.as_slice(), &aad)?);
        output.write_all(&header)?;

        let mut cur = read_block(input, block as usize)?;
        for n in 0u64.. {
            // erst wenn der nächste Block gelesen ist, steht fest, ob dieser der letzte war
            let next = if cur.len() == block as usize { read_block(input, block as usize)? } else { Zeroizing::new(Vec::new()) };
            let last = next.is_empty();
            output.write_all(&encrypt(&file_key, &block_nonce(n, last), &cur, b"")?)?;
            if last {
                break;
            }
            cur = next;
        }
        Ok(())
    }

    /// Schreibt Block für Block. Bei Fehler ist `output` unvollständig und muss verworfen werden
    /// (Aufrufer schreibt in eine Temp-Datei und benennt erst nach Ok um).
    pub fn decrypt_file(&self, input: &mut impl Read, output: &mut impl Write) -> Result<()> {
        let header = read_block(input, HEADER_LEN)?;
        ensure!(header.len() == HEADER_LEN && &header[..4] == MAGIC, "keine Tresor-Datei");
        ensure!(header[4] == VERSION, "unbekannte Dateiversion {}", header[4]);
        let block = u32::from_be_bytes(header[5..9].try_into()?);
        ensure!((MIN_BLOCK..=MAX_BLOCK).contains(&block), "unzulässige Blockgröße");
        let aad = [&header[..25], &self.id].concat();
        let file_key = to_key(&open(&self.subkey("files"), &header[25..], &aad)?)?;

        let full = block as usize + TAG;
        let mut cur = read_block(input, full)?;
        for n in 0u64.. {
            let next = if cur.len() == full { read_block(input, full)? } else { Zeroizing::new(Vec::new()) };
            let last = next.is_empty();
            if cur.len() < TAG {
                bail!("Datei ist abgeschnitten");
            }
            let plain = Zeroizing::new(decrypt(&file_key, &block_nonce(n, last), &cur, b"").context("Block beschädigt, vertauscht oder Datei abgeschnitten")?);
            output.write_all(&plain)?;
            if last {
                break;
            }
            cur = next;
        }
        Ok(())
    }
}

/// Größe der verschlüsselten Datei (für Kontingent und Multipart-Upload vorab nötig)
pub fn encrypted_len(plain: u64) -> u64 {
    let blocks = plain.div_ceil(BLOCK_SIZE as u64).max(1);
    HEADER_LEN as u64 + plain + blocks * TAG as u64
}

fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 255 && n != "." && n != ".." && !n.contains(['/', '\\', '\0'])
}

/// Zähler + Kennzeichen „letzter Block“; eindeutig, weil jede Datei ihren eigenen Schlüssel hat
fn block_nonce(n: u64, last: bool) -> [u8; 12] {
    let mut nonce = [0u8; 12];
    nonce[3..11].copy_from_slice(&n.to_be_bytes());
    nonce[11] = last as u8;
    nonce
}

fn read_block(input: &mut impl Read, len: usize) -> Result<Zeroizing<Vec<u8>>> {
    let mut buf = Zeroizing::new(Vec::with_capacity(len));
    input.take(len as u64).read_to_end(&mut buf)?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAST: KdfParams = KdfParams { m_kib: 19 * 1024, t: 2, p: 1 };
    const PW: &str = "nur-fuer-tests-1234";
    const B: usize = 1024;

    fn vault() -> Vault {
        Vault { id: random(), key: Zeroizing::new(random()) }
    }
    fn enc(v: &Vault, plain: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        v.encrypt_blocks(B as u32, &mut &plain[..], &mut out).unwrap();
        out
    }
    fn dec(v: &Vault, data: &[u8]) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        v.decrypt_file(&mut &data[..], &mut out)?;
        Ok(out)
    }
    fn pattern(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i % 251) as u8).collect()
    }

    #[test]
    fn roundtrip_at_block_edges() {
        let v = vault();
        for n in [0, 1, B - 1, B, B + 1, 3 * B, 3 * B + 7] {
            assert_eq!(dec(&v, &enc(&v, &pattern(n))).unwrap(), pattern(n), "Länge {n}");
        }
    }

    #[test]
    fn size_is_predictable() {
        let v = vault();
        for n in [0, 1, BLOCK_SIZE as usize, BLOCK_SIZE as usize + 1] {
            let mut out = Vec::new();
            v.encrypt_file(&mut &pattern(n)[..], &mut out).unwrap();
            assert_eq!(out.len() as u64, encrypted_len(n as u64));
        }
    }

    #[test]
    fn tampering_is_detected() {
        let v = vault();
        let good = enc(&v, &pattern(3 * B));
        let full = B + TAG;
        let block = |i: usize| &good[HEADER_LEN + i * full..HEADER_LEN + (i + 1) * full];
        // jede Kopfstelle und eine Stelle je Block kippen
        for pos in (0..HEADER_LEN).chain((0..3).map(|i| HEADER_LEN + i * full + 5)) {
            let mut bad = good.clone();
            bad[pos] ^= 1;
            assert!(dec(&v, &bad).is_err(), "Byte {pos}");
        }
        let swapped = [&good[..HEADER_LEN], block(1), block(0), block(2)].concat();
        let dropped = [&good[..HEADER_LEN], block(0), block(2)].concat();
        let doubled = [&good[..], block(2)].concat();
        let foreign = enc(&v, &pattern(3 * B));
        let mixed = [&good[..HEADER_LEN + full], &foreign[HEADER_LEN + full..]].concat();
        for (name, bad) in [("vertauscht", swapped), ("fehlt", dropped), ("angehängt", doubled), ("fremder Block", mixed)] {
            assert!(dec(&v, &bad).is_err(), "{name}");
        }
        for cut in [0, HEADER_LEN, HEADER_LEN + full, HEADER_LEN + 2 * full, good.len() - 1] {
            assert!(dec(&v, &good[..cut]).is_err(), "abgeschnitten bei {cut}");
        }
        assert!(dec(&vault(), &good).is_err(), "fremder Tresor");
    }

    #[test]
    fn same_file_looks_different_every_time() {
        let v = vault();
        assert_ne!(enc(&v, b"gleich")[HEADER_LEN..], enc(&v, b"gleich")[HEADER_LEN..]);
        assert_ne!(v.encrypt_name("a.jpg").unwrap(), v.encrypt_name("a.jpg").unwrap());
    }

    #[test]
    fn names() {
        let v = vault();
        for n in ["a", "Urlaub 2026 – Übersicht.jpg", &"x".repeat(32), &"x".repeat(255)] {
            assert_eq!(v.decrypt_name(&v.encrypt_name(n).unwrap()).unwrap(), n);
        }
        assert_eq!(v.encrypt_name("a").unwrap().len(), v.encrypt_name("abcdefghij.pdf").unwrap().len());
        for bad in ["", ".", "..", "../x", "a/b", "a\\b"] {
            assert!(v.encrypt_name(bad).is_err(), "{bad}");
        }
        assert!(vault().decrypt_name(&v.encrypt_name("a").unwrap()).is_err());
    }

    #[test]
    fn pairing_code_carries_id_and_key() {
        let v = vault();
        let code = v.pairing_code();
        let parts: Vec<&str> = code.split(':').collect();
        assert_eq!(parts[0], "PXT1");
        assert_eq!(B64.decode(parts[1]).unwrap(), v.id);
        assert_eq!(B64.decode(parts[2]).unwrap(), v.key.as_slice());
    }

    #[test]
    fn password_recovery_and_change() {
        let (v, mut file, recovery) = create(PW, FAST).unwrap();
        let data = enc(&v, b"geheim");
        assert_eq!(dec(&unlock(&file, PW).unwrap(), &data).unwrap(), b"geheim");
        assert!(unlock(&file, "falsches-kennwort").is_err());

        let typed = recovery.to_lowercase().replace('-', " ").replace('0', "o");
        assert_eq!(dec(&unlock_with_recovery(&file, &typed).unwrap(), &data).unwrap(), b"geheim");
        assert!(unlock_with_recovery(&file, &recovery[..recovery.len() - 5]).is_err());

        v.set_password(&mut file, "neues-kennwort-5678", FAST).unwrap();
        assert!(unlock(&file, PW).is_err());
        assert_eq!(dec(&unlock(&file, "neues-kennwort-5678").unwrap(), &data).unwrap(), b"geheim");
        assert!(unlock_with_recovery(&file, &recovery).is_ok());

        assert!(create("kurz", FAST).is_err());
        let mut weak = file.clone();
        weak.kdf.m_kib = 8;
        assert!(unlock(&weak, "neues-kennwort-5678").is_err());
    }

    // ---- feste Testdaten, die auch die Android-App lesen muss ----

    #[derive(Serialize, Deserialize)]
    struct Vector {
        password: String,
        recovery: String,
        keyfile: KeyFile,
        name_plain: String,
        name_encrypted: String,
        plain_len: usize,
        file_base64: String,
    }
    const PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/tresor/v1.json");

    #[test]
    #[ignore = "erzeugt die Testdaten neu; nur bei einer neuen Formatversion"]
    fn write_vector() {
        let (v, keyfile, recovery) = create(PW, KdfParams::default()).unwrap();
        let name = "Urlaub – Ostsee.jpg";
        let x = Vector {
            password: PW.into(),
            recovery: recovery.to_string(),
            keyfile,
            name_plain: name.into(),
            name_encrypted: v.encrypt_name(name).unwrap(),
            plain_len: 2500,
            file_base64: B64.encode(enc(&v, &pattern(2500))),
        };
        std::fs::write(PATH, serde_json::to_string_pretty(&x).unwrap() + "\n").unwrap();
    }

    #[test]
    fn stored_vector_stays_readable() {
        let x: Vector = serde_json::from_str(&std::fs::read_to_string(PATH).unwrap()).unwrap();
        for v in [unlock(&x.keyfile, &x.password).unwrap(), unlock_with_recovery(&x.keyfile, &x.recovery).unwrap()] {
            assert_eq!(v.decrypt_name(&x.name_encrypted).unwrap(), x.name_plain);
            assert_eq!(dec(&v, &B64.decode(&x.file_base64).unwrap()).unwrap(), pattern(x.plain_len));
        }
    }
}
