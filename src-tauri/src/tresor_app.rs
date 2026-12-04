//! Befehle für den Tresor-Bereich. Bewusst getrennt vom automatischen Abgleich: hier passiert nur, was man anklickt.
//! Auf die Platte kommt als Zwischenstand nur Geheimtext (Hochladen) oder die Zieldatei selbst (Speichern).

use crate::api::{Progress, RemoteItem};
use crate::tresor::{self, KdfParams, Vault};
use crate::App;
use serde::Serialize;
use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::State;

const NAME: &str = "Tresor";

#[derive(Serialize)]
pub struct Entry {
    id: String,
    name: String,
    folder: bool,
    size: u64,
}

#[derive(Serialize)]
pub struct Listing {
    exists: bool,
    unlocked: bool,
    folder: String,
    root: String,
    parent: Option<String>,
    path: Vec<String>,
    entries: Vec<Entry>,
}

fn err(e: impl std::fmt::Display) -> String {
    format!("{e:#}")
}

async fn tree(app: &App) -> Result<(Vec<RemoteItem>, Option<RemoteItem>), String> {
    let all = app.engine.api.tree_with_vault().await.map_err(err)?;
    let root = all.iter().find(|i| i.tresor_root).cloned();
    Ok((all, root))
}

/// Ordner im Tresor prüfen: nie in einen normalen Ordner verschlüsselt (oder unverschlüsselt) schreiben
fn vault_folder<'a>(all: &'a [RemoteItem], id: &str) -> Result<&'a RemoteItem, String> {
    all.iter().find(|i| i.item_id == id && i.tresor && i.folder()).ok_or_else(|| "Dieser Ordner liegt nicht im Tresor.".into())
}

fn locked() -> String {
    "Der Tresor ist gesperrt.".into()
}

#[tauri::command]
pub async fn vault_list(app: State<'_, App>, folder: Option<String>) -> Result<Listing, String> {
    let (all, root) = tree(&app).await?;
    let guard = app.vault.lock().await;
    let mut out = Listing { exists: root.is_some(), unlocked: guard.is_some(), folder: String::new(), root: String::new(), parent: None, path: vec![], entries: vec![] };
    let (Some(root), Some(vault)) = (root, guard.as_ref()) else { return Ok(out) };
    let here = match folder.as_deref() {
        Some(f) if !f.is_empty() => vault_folder(&all, f).map(|i| i.item_id.clone()).unwrap_or_else(|_| root.item_id.clone()),
        _ => root.item_id.clone(),
    };
    let name = |i: &RemoteItem| vault.decrypt_name(&i.name).unwrap_or_else(|_| "(nicht lesbar)".into());
    let mut cur = all.iter().find(|i| i.item_id == here);
    while let Some(i) = cur.filter(|i| !i.tresor_root && out.path.len() < 64) {
        out.path.insert(0, name(i));
        out.parent.get_or_insert_with(|| i.parent_id.clone());
        cur = all.iter().find(|p| p.item_id == i.parent_id);
    }
    out.entries = all.iter().filter(|i| i.parent_id == here).map(|i| Entry { id: i.item_id.clone(), name: name(i), folder: i.folder(), size: i.size }).collect();
    out.entries.sort_by(|a, b| b.folder.cmp(&a.folder).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out.folder = here;
    out.root = root.item_id;
    Ok(out)
}

/// Gibt den Wiederherstellungsschlüssel zurück; er wird nirgends gespeichert
#[tauri::command]
pub async fn vault_create(app: State<'_, App>, password: String) -> Result<String, String> {
    if tree(&app).await?.1.is_some() {
        return Err("Es gibt schon einen Tresor.".into());
    }
    let (vault, keyfile, recovery) = tauri::async_runtime::spawn_blocking(move || tresor::create(&password, KdfParams::default())).await.map_err(err)?.map_err(err)?;
    app.engine.api.create_vault(NAME, &keyfile).await.map_err(err)?;
    *app.vault.lock().await = Some(vault);
    Ok(recovery.to_string())
}

/// Kennwort oder Wiederherstellungsschlüssel
#[tauri::command]
pub async fn vault_unlock(app: State<'_, App>, secret: String) -> Result<(), String> {
    let root = tree(&app).await?.1.ok_or("Es gibt noch keinen Tresor.")?;
    let keyfile = app.engine.api.keyfile(&root.item_id).await.map_err(err)?;
    let vault = tauri::async_runtime::spawn_blocking(move || tresor::unlock(&keyfile, &secret).or_else(|_| tresor::unlock_with_recovery(&keyfile, &secret)))
        .await
        .map_err(err)?
        .map_err(|_| "Kennwort oder Wiederherstellungsschlüssel stimmt nicht.".to_string())?;
    *app.vault.lock().await = Some(vault);
    Ok(())
}

/// QR-Code für ein neues Handy. Nur bei entsperrtem Tresor.
#[tauri::command]
pub async fn vault_qr(app: State<'_, App>) -> Result<String, String> {
    let guard = app.vault.lock().await;
    let vault = guard.as_ref().ok_or_else(locked)?;
    let code = qrcode::QrCode::new(vault.pairing_code().as_bytes()).map_err(err)?;
    Ok(code.render::<qrcode::render::svg::Color>().min_dimensions(280, 280).build())
}

#[tauri::command]
pub async fn vault_lock(app: State<'_, App>) -> Result<(), String> {
    *app.vault.lock().await = None;
    Ok(())
}

fn temp_path() -> Result<PathBuf, String> {
    let dir = dirs::cache_dir().ok_or("Kein Cache-Ordner")?.join("plexcloud-tresor");
    std::fs::create_dir_all(&dir).map_err(err)?;
    Ok(dir.join(format!("{:016x}.pxtr", rand::random::<u64>())))
}

fn encrypt_to(vault: &Vault, source: &Path, target: &Path) -> anyhow::Result<()> {
    let mut out = BufWriter::new(File::create(target)?);
    vault.encrypt_file(&mut BufReader::new(File::open(source)?), &mut out)?;
    out.flush()?;
    Ok(())
}

/// Dateien hinzufügen. Gleicher Name im selben Ordner wird eine neue Version.
#[tauri::command]
pub async fn vault_add(app: State<'_, App>, folder: String, paths: Vec<String>) -> Result<usize, String> {
    let (all, _) = tree(&app).await?;
    vault_folder(&all, &folder)?;
    let guard = app.vault.lock().await;
    let vault = guard.as_ref().ok_or_else(locked)?;
    let mut done = 0;
    for p in paths {
        let source = PathBuf::from(p);
        if !source.is_file() {
            continue;
        }
        let name = source.file_name().and_then(|n| n.to_str()).ok_or("Dateiname nicht lesbar")?;
        let replace = all.iter().find(|i| i.parent_id == folder && !i.folder() && vault.decrypt_name(&i.name).is_ok_and(|n| n == name)).map(|i| i.item_id.clone());
        let tmp = temp_path()?;
        let result = match encrypt_to(vault, &source, &tmp).and_then(|_| vault.encrypt_name(name)) {
            Ok(enc) => app.engine.api.upload_vault(&tmp, &enc, &folder, replace.as_deref(), &Arc::new(Progress::default())).await,
            Err(e) => Err(e),
        };
        let _ = std::fs::remove_file(&tmp);
        result.map_err(|e| format!("{name}: {e:#}"))?;
        done += 1;
    }
    Ok(done)
}

/// Unter Windows sind manche Namen gefährlich („C:x“ verlässt den Zielordner, „NUL“ ist ein Gerät)
fn local_name(name: &str, windows: bool) -> String {
    if !windows {
        return name.to_string();
    }
    let clean: String = name.chars().map(|c| if c < ' ' || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    let clean = clean.trim_end_matches(['.', ' ']);
    let stem = clean.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()));
    if clean.is_empty() || device { format!("_{clean}") } else { clean.to_string() }
}

/// Nie eine vorhandene Datei überschreiben
fn free_name(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (base, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    (2..).map(|n| dir.join(format!("{base} ({n}){ext}"))).find(|p| !p.exists()).expect("freier Name")
}

/// Erst vollständig entschlüsseln, dann umbenennen: eine beschädigte Datei hinterlässt nichts
fn decrypt_to(vault: &Vault, source: &Path, target: &Path) -> anyhow::Result<()> {
    let part = target.with_file_name(format!(".{:016x}.plexcloud-part", rand::random::<u64>()));
    let result = (|| {
        let mut out = BufWriter::new(File::create(&part)?);
        vault.decrypt_file(&mut BufReader::new(File::open(source)?), &mut out)?;
        out.flush()?;
        std::fs::rename(&part, target)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

#[tauri::command]
pub async fn vault_get(app: State<'_, App>, id: String, dir: String) -> Result<String, String> {
    let (all, _) = tree(&app).await?;
    let item = all.iter().find(|i| i.item_id == id && i.tresor && !i.folder()).ok_or("Datei nicht gefunden")?;
    let guard = app.vault.lock().await;
    let vault = guard.as_ref().ok_or_else(locked)?;
    let name = vault.decrypt_name(&item.name).map_err(err)?;
    let target = free_name(Path::new(&dir), &local_name(&name, cfg!(windows)));
    let tmp = temp_path()?;
    let result = match app.engine.api.download(&id, &tmp, &Progress::default()).await {
        Ok(()) => decrypt_to(vault, &tmp, &target),
        Err(e) => Err(e),
    };
    let _ = std::fs::remove_file(&tmp);
    result.map_err(err)?;
    Ok(target.display().to_string())
}

#[tauri::command]
pub async fn vault_mkdir(app: State<'_, App>, folder: String, name: String) -> Result<(), String> {
    let (all, _) = tree(&app).await?;
    vault_folder(&all, &folder)?;
    let guard = app.vault.lock().await;
    let enc = guard.as_ref().ok_or_else(locked)?.encrypt_name(name.trim()).map_err(err)?;
    app.engine.api.create_vault_folder(&enc, &folder).await.map_err(err)
}

/// In den Papierkorb (30 Tage wiederherstellbar). Der Tresor selbst lässt sich hier nicht löschen.
#[tauri::command]
pub async fn vault_trash(app: State<'_, App>, id: String) -> Result<(), String> {
    let (all, _) = tree(&app).await?;
    if !all.iter().any(|i| i.item_id == id && i.tresor && !i.tresor_root) || app.vault.lock().await.is_none() {
        return Err(locked());
    }
    app.engine.api.trash(&id).await.map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_names_stay_inside_the_target_folder() {
        for (from, to) in [("C:evil", "C_evil"), ("a.txt:strom", "a.txt_strom"), ("NUL", "_NUL"), ("com1.txt", "_com1.txt"), ("bild. ", "bild"), ("Urlaub 2026.jpg", "Urlaub 2026.jpg"), ("...", "_")] {
            assert_eq!(local_name(from, true), to, "{from}");
        }
        assert_eq!(local_name("12:30.txt", false), "12:30.txt");
    }

    #[test]
    fn disk_roundtrip_never_overwrites_and_leaves_nothing_on_damage() {
        let d = tempfile::tempdir().unwrap();
        let (vault, _, _) = tresor::create("nur-fuer-tests-1234", KdfParams { m_kib: 19 * 1024, t: 2, p: 1 }).unwrap();
        let plain = d.path().join("a.txt");
        std::fs::write(&plain, b"geheimer inhalt").unwrap();
        let cipher = d.path().join("c.pxtr");
        encrypt_to(&vault, &plain, &cipher).unwrap();
        assert!(!std::fs::read(&cipher).unwrap().windows(6).any(|w| w == b"geheim"));

        let target = free_name(d.path(), "a.txt");
        assert!(target.ends_with("a (2).txt"));
        decrypt_to(&vault, &cipher, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"geheimer inhalt");

        let mut bad = std::fs::read(&cipher).unwrap();
        *bad.last_mut().unwrap() ^= 1;
        std::fs::write(&cipher, bad).unwrap();
        let other = d.path().join("b.txt");
        assert!(decrypt_to(&vault, &cipher, &other).is_err());
        assert!(!other.exists());
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 3);
    }
}
