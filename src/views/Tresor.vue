<script setup lang="ts">
import { onMounted, onUnmounted, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";

interface Entry { id: string; name: string; folder: boolean; size: number }
interface Listing { exists: boolean; unlocked: boolean; folder: string; root: string; parent: string | null; path: string[]; entries: Entry[] }

const list = ref<Listing | null>(null);
const busy = ref("");
const error = ref("");
const note = ref("");
const password = ref("");
const repeat = ref("");
const recovery = ref("");
const noted = ref(false);
const newFolder = ref("");
const confirmTrash = ref("");
const pairing = ref(false);
const qr = ref("");
let qrTimer = 0;
function closeQr() { window.clearTimeout(qrTimer); qr.value = ""; pairing.value = false; }
const showQr = () => run("QR-Code wird erzeugt …", async () => {
  const svg = await invoke<string>("vault_qr");
  pairing.value = true;
  qr.value = "data:image/svg+xml;utf8," + encodeURIComponent(svg);
  qrTimer = window.setTimeout(closeQr, 60_000);
});

async function run(label: string, f: () => Promise<unknown>) {
  if (busy.value) return;
  busy.value = label; error.value = ""; note.value = "";
  try { await f(); } catch (e) { error.value = String(e); } finally { busy.value = ""; }
}
async function load(folder = list.value?.folder) {
  list.value = await invoke<Listing>("vault_list", { folder: folder || null });
}
const go = (folder: string) => run("Lädt …", () => load(folder));

const create = () => run("Tresor wird angelegt …", async () => {
  if (password.value !== repeat.value) throw "Die beiden Kennwörter sind verschieden.";
  recovery.value = await invoke<string>("vault_create", { password: password.value });
  password.value = repeat.value = "";
  await load("");
});
const unlock = () => run("Wird entsperrt …", async () => {
  await invoke("vault_unlock", { secret: password.value });
  password.value = "";
  await load("");
});
const lock = () => run("", async () => { closeQr(); await invoke("vault_lock"); await load(""); });
const add = () => run("Verschlüsseln und Hochladen …", async () => {
  const paths = await open({ multiple: true, title: "Dateien in den Tresor legen" });
  if (!paths) return;
  const n = await invoke<number>("vault_add", { folder: list.value!.folder, paths });
  await load();
  note.value = `${n} Datei(en) verschlüsselt hochgeladen. Die Originale bleiben, wo sie sind.`;
});
const save = (e: Entry) => run("Herunterladen und Entschlüsseln …", async () => {
  const dir = await open({ directory: true, title: "Speichern in" });
  if (!dir) return;
  note.value = "Gespeichert: " + await invoke<string>("vault_get", { id: e.id, dir });
});
const mkdir = () => run("Ordner wird angelegt …", async () => {
  await invoke("vault_mkdir", { folder: list.value!.folder, name: newFolder.value });
  newFolder.value = "";
  await load();
});
const trash = (e: Entry) => run("In den Papierkorb …", async () => {
  await invoke("vault_trash", { id: e.id });
  confirmTrash.value = "";
  await load();
});
const size = (n: number) => (n < 1024 * 1024 ? `${Math.ceil(n / 1024)} KB` : `${(n / 1024 / 1024).toLocaleString("de-DE", { maximumFractionDigits: 1 })} MB`);

onMounted(() => go(""));
onUnmounted(closeQr);
</script>

<template>
  <h2>Tresor</h2>
  <p v-if="error" class="bad" role="alert">{{ error }}</p>
  <p v-if="busy" class="muted">{{ busy }}</p>
  <p v-if="note" class="muted">{{ note }}</p>

  <div v-if="recovery" class="card box">
    <b>Dein Wiederherstellungsschlüssel. Er wird nur jetzt angezeigt.</b>
    <p class="mono key">{{ recovery }}</p>
    <p class="muted">Aufschreiben oder ausdrucken und getrennt vom Rechner aufbewahren. Sind Kennwort und Schlüssel weg, sind die Daten weg.</p>
    <label><input v-model="noted" type="checkbox" /> Ich habe ihn notiert.</label>
    <button class="btn" :disabled="!noted" @click="recovery = ''">Weiter</button>
  </div>

  <template v-else-if="list">
    <form v-if="!list.exists" class="card box" @submit.prevent="create">
      <p>Dateien im Tresor werden auf diesem Rechner verschlüsselt, samt Namen. Der Server kann sie nicht lesen.</p>
      <input v-model="password" class="field" type="password" placeholder="Neues Tresor-Kennwort (mindestens 10 Zeichen)" autocomplete="new-password" />
      <input v-model="repeat" class="field" type="password" placeholder="Kennwort wiederholen" autocomplete="new-password" />
      <button class="btn" :disabled="!!busy || password.length < 10">Tresor anlegen</button>
    </form>
    <form v-else-if="!list.unlocked" class="card box" @submit.prevent="unlock">
      <input v-model="password" class="field" type="password" placeholder="Tresor-Kennwort oder Wiederherstellungsschlüssel" autocomplete="off" />
      <button class="btn" :disabled="!!busy || !password">Entsperren</button>
    </form>
    <template v-else>
      <div class="row">
        <a @click="go('')">Tresor</a><span v-if="list.path.length" class="muted">/ {{ list.path.join(" / ") }}</span>
        <a v-if="list.parent" @click="go(list.parent)">← zurück</a>
        <span style="flex: 1" />
        <button class="btn ghost" @click="showQr">Handy verbinden</button>
        <button class="btn ghost" @click="lock">Sperren</button>
        <button class="btn" :disabled="!!busy" @click="add">Dateien hinzufügen</button>
      </div>
      <div v-if="pairing" class="card box">
        <img :src="qr" alt="QR-Code zum Verbinden" width="280" height="280" />
        <p>Am Handy: Tresor öffnen → „QR-Code vom Rechner scannen“. Der Code ist dein Tresorschlüssel, also nicht fotografieren oder teilen. Er verschwindet nach 60 Sekunden.</p>
        <button class="btn ghost" @click="closeQr">Schließen</button>
      </div>
      <form class="row" @submit.prevent="mkdir">
        <input v-model="newFolder" class="field" placeholder="Neuer Ordner" />
        <button class="btn ghost" :disabled="!!busy || !newFolder.trim()">Anlegen</button>
      </form>
      <div class="card">
        <p v-if="!list.entries.length" class="muted pad">Noch leer.</p>
        <div v-for="e in list.entries" :key="e.id" class="row pad">
          <a v-if="e.folder" @click="go(e.id)">📁 {{ e.name }}</a>
          <span v-else>{{ e.name }} <span class="muted small">{{ size(e.size) }}</span></span>
          <span style="flex: 1" />
          <button v-if="!e.folder" class="btn ghost" :disabled="!!busy" @click="save(e)">Speichern …</button>
          <button v-if="confirmTrash === e.id" class="btn danger" :disabled="!!busy" @click="trash(e)">Wirklich in den Papierkorb</button>
          <button v-else class="btn ghost" @click="confirmTrash = e.id">Löschen</button>
        </div>
      </div>
    </template>
  </template>
</template>

<style scoped>
.box { padding: 18px; display: flex; flex-direction: column; gap: 10px; max-width: 520px; }
.row { display: flex; align-items: center; gap: 10px; }
.pad { padding: 8px 14px; }
.bad { color: var(--bad); }
.key { font-size: 16px; user-select: all; word-break: break-all; }
</style>
