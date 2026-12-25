<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import Switch from "$lib/Switch.svelte";

  interface AppSettings {
    last_device: { name: string; address: string } | null;
    auto_connect: boolean;
    low_battery_alert: boolean;
    run_in_background: boolean;
    shortcut: string | null;
    autostart: boolean;
  }

  let settings = $state<AppSettings | null>(null);
  let recording = $state(false);
  let error = $state<string | null>(null);

  onMount(load);

  async function load() {
    try {
      settings = await invoke<AppSettings>("get_settings");
    } catch (e) {
      error = String(e);
    }
  }

  async function save(change: Partial<AppSettings>) {
    if (!settings) return;
    error = null;
    settings = { ...settings, ...change };
    try {
      await invoke("save_settings", { settings });
    } catch (e) {
      error = String(e);
      const failure = error;
      await load();
      error = failure;
    }
  }

  const keyName = (code: string) => code.replace(/^(Key|Digit)/, "");

  function record(e: KeyboardEvent) {
    if (!recording || e.key === "Tab") return;
    e.preventDefault();
    if (e.key === "Escape") { recording = false; return; }
    if (["Control", "Shift", "Alt", "Meta", "AltGraph"].includes(e.key)) return;
    if (!/^(Key[A-Z]|Digit\d|F\d{1,2})$/.test(e.code)) {
      error = "Usá una letra, un número o una tecla F1 a F12.";
      return;
    }
    if (!e.ctrlKey && !e.altKey) {
      error = "Sumale Ctrl o Alt, así no choca con lo que escribís.";
      return;
    }
    recording = false;
    const keys = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", keyName(e.code)];
    save({ shortcut: keys.filter(Boolean).join("+") });
  }
</script>

{#if settings}
  <section>
    <h2>Conexión</h2>
    <Switch checked={settings.auto_connect} label="Conectar sola"
      hint={settings.last_device ? `Usa los últimos: ${settings.last_device.name}` : "Usa los últimos auriculares que conectaste"}
      onchange={(v) => save({ auto_connect: v })} />
    <Switch checked={settings.low_battery_alert} label="Avisar batería baja" hint="Notificación de Windows al llegar al 20 %"
      onchange={(v) => save({ low_battery_alert: v })} />
  </section>
  <section>
    <h2>Programa</h2>
    <Switch checked={settings.autostart} label="Iniciar con Windows" hint="Arranca oculta, junto al reloj"
      onchange={(v) => save({ autostart: v })} />
    <Switch checked={settings.run_in_background} label="Seguir abierta al cerrar" hint="La cruz la deja junto al reloj en vez de cerrarla"
      onchange={(v) => save({ run_in_background: v })} />
    <div class="row">
      <span class="row-text">
        <span class="row-label" id="shortcut-label">Atajo para cambiar el ruido</span>
        <span class="hint">{recording ? "Apretá la combinación. Esc cancela" : "Funciona desde cualquier programa"}</span>
      </span>
      <span class="shortcut">
        <button class="key" class:recording aria-labelledby="shortcut-label shortcut-value" id="shortcut-value"
          onclick={() => { recording = !recording; error = null; }} onkeydown={record} onblur={() => (recording = false)}>
          {recording ? "Esperando…" : (settings.shortcut?.replaceAll("+", " + ") ?? "Elegir")}
        </button>
        {#if settings.shortcut && !recording}
          <button class="clear" onclick={() => save({ shortcut: null })}>Quitar</button>
        {/if}
      </span>
    </div>
  </section>
{/if}
{#if error}<p class="problem" role="alert">{error}</p>{/if}

<style>
  section, .problem { width: 100%; max-width: 560px; margin-inline: auto; padding-inline: 20px; }
  h2 { font-size: 15px; font-weight: 650; margin-block: 22px 6px; }
  .shortcut { display: flex; flex-direction: column; align-items: flex-end; gap: 4px; flex: none; }
  .key { min-width: 108px; height: 38px; padding-inline: 12px; border: 1px solid var(--line); border-radius: 10px; background: var(--raised); font-weight: 550; }
  .key:hover { background: var(--hover); }
  .key.recording { border-color: var(--accent); color: var(--accent); }
  .clear { color: var(--accent); font-size: 12.5px; font-weight: 600; }
  .clear:hover { text-decoration: underline; }
  .problem { margin-block: 12px; color: var(--danger); }
</style>
