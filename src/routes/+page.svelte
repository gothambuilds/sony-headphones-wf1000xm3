<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import DeviceDrawing from "$lib/Device.svelte";
  import Equalizer from "$lib/Equalizer.svelte";
  import Icon, { type IconName } from "$lib/Icon.svelte";
  import SettingsPanel from "$lib/Settings.svelte";
  import Switch from "$lib/Switch.svelte";

  interface Device { name: string; address: string; model?: string }
  interface Capabilities {
    model: string;
    max_ambient_level: number;
    supports_focus_on_voice: boolean;
    supports_speak_to_chat: boolean;
    supports_equalizer: boolean;
    supports_dsee: boolean;
    supports_vpt: boolean;
    supports_sound_position: boolean;
    dual_battery: boolean;
    live_state: boolean;
  }
  interface BatteryInfo {
    level: number;
    charging: boolean;
    right_level?: number | null;
    right_charging?: boolean | null;
    case_level?: number | null;
    case_charging?: boolean | null;
  }
  interface BatteryCell { level: number; charging: boolean }
  interface CommandResult { success: boolean; message: string }
  interface MediaState { title: string; artist: string; playing: boolean }
  // State read from the device; null means it was not reported
  interface DeviceState {
    battery_left: BatteryCell | null;
    battery_right: BatteryCell | null;
    battery_case: BatteryCell | null;
    anc: { mode: AncMode; level: number; focus_on_voice: boolean } | null;
    eq: { preset: string; bands: number[] | null } | null;
    dsee: boolean | null;
    pause_when_removed: boolean | null;
    touch: { left: string; right: string } | null;
  }
  interface Status {
    device: Device | null;
    capabilities: Capabilities | null;
    live: DeviceState | null;
    // Device the app connects to by itself as soon as it is available
    waiting_for: string | null;
  }
  type AncMode = "off" | "nc" | "ambient" | "wind";
  type Finish = "black" | "silver";

  const MODES: { id: AncMode; label: string; icon: IconName }[] = [
    { id: "nc", label: "Cancelación", icon: "nc" },
    { id: "ambient", label: "Ambiente", icon: "ambient" },
    { id: "off", label: "Apagado", icon: "off" },
  ];
  const WIND = { id: "wind" as AncMode, label: "Viento", icon: "wind" as IconName };
  const TOUCH = [["playback", "Reproducción"], ["noise", "Control de ruido"], ["volume", "Volumen"], ["off", "Nada"]];
  const EQ_SOUND = [
    ["bright", "Brillante"], ["excited", "Animado"], ["mellow", "Suave"], ["relaxed", "Relajado"],
    ["vocal", "Vocal"], ["treble", "Más agudos"], ["bass", "Más graves"], ["speech", "Voz hablada"],
  ];
  const EQ_CUSTOM = [["manual", "Manual"], ["custom1", "Personalizado 1"], ["custom2", "Personalizado 2"]];
  const EQ_GENRE = [
    ["rock", "Rock"], ["pop", "Pop"], ["jazz", "Jazz"], ["dance", "Dance"],
    ["edm", "EDM"], ["rnb", "R&B / Hip-Hop"], ["acoustic", "Acústico"],
  ];

  let devices = $state<Device[]>([]);
  let connected = $state<Device | null>(null);
  let capabilities = $state<Capabilities | null>(null);
  let connectingTo = $state<string | null>(null);
  let isScanning = $state(false);
  let hasScanned = $state(false);
  let error = $state<string | null>(null);
  let ready = $state(false);
  let waitingFor = $state<string | null>(null);
  let showSettings = $state(false);

  let ancMode = $state<AncMode | null>("off");
  let ambientLevel = $state(10);
  let focusOnVoice = $state(false);
  let volume = $state(20);
  let eqPreset = $state("off");
  let eqBands = $state<number[] | null>(null);
  let dsee = $state<boolean | null>(false);
  let pauseWhenRemoved = $state<boolean | null>(null);
  let touch = $state({ left: "", right: "" });
  let vptPreset = $state("off");
  let soundPosition = $state("off");
  let speakToChat = $state(false);
  let speakSensitivity = $state("medium");
  let speakTimeout = $state(15);

  let batteryInfo = $state<BatteryInfo | null>(null);
  let liveState = $state<DeviceState | null>(null);
  let isReading = $state(false);
  let media = $state<MediaState | null>(null);
  let finish = $state<Finish>("black");

  let live = $derived(capabilities?.live_state ?? false);
  let modes = $derived(live ? [MODES[0], MODES[1], WIND, MODES[2]] : MODES);
  let maxAmbient = $derived(capabilities?.max_ambient_level ?? 20);

  let batteries = $derived.by(() => {
    const b = batteryInfo;
    const cell = (level?: number | null, charging?: boolean | null) =>
      level == null ? null : { level, charging: !!charging };
    return [
      { kind: "left" as const, name: "Izquierdo", cell: live ? liveState?.battery_left : cell(b?.level, b?.charging) },
      { kind: "case" as const, name: "Estuche", cell: live ? liveState?.battery_case : cell(b?.case_level, b?.case_charging) },
      { kind: "right" as const, name: "Derecho", cell: live ? liveState?.battery_right : cell(b?.right_level, b?.right_charging) },
    ];
  });

  onMount(() => {
    if (localStorage.getItem("finish") === "silver") finish = "silver";
    const stop = listen<Status>("status", (e) => applyStatus(e.payload));
    start();
    return () => stop.then((f) => f());
  });

  async function start() {
    try {
      await invoke("init_bluetooth");
      await sync(false);
    } catch {
      error = "No se pudo iniciar el Bluetooth. Fijate que esté activado en Windows.";
    }
    ready = true;
    if (!connected && !waitingFor) await scan();
  }

  function setFinish(value: Finish) {
    finish = value;
    localStorage.setItem("finish", value);
  }

  // ---- Connection ----

  async function scan() {
    if (isScanning) return;
    isScanning = true;
    error = null;
    try {
      devices = await invoke<Device[]>("discover_devices");
    } catch {
      error = "No se pudo buscar. Fijate que el Bluetooth de Windows esté activado.";
    } finally {
      isScanning = false;
      hasScanned = true;
    }
  }

  async function connect(device: Device) {
    if (connectingTo) return;
    connectingTo = device.address;
    error = null;
    try {
      const result = await invoke<CommandResult>("connect_device", { address: device.address, name: device.name });
      if (!result.success) throw new Error(result.message);
      await sync(false);
    } catch (e) {
      console.error(e);
      error = "No se pudo conectar. Sacalos del estuche, revisá que estén conectados en Windows y cerrá la app de Sony del celular.";
    } finally {
      connectingTo = null;
    }
  }

  // Disconnecting also stops the automatic connection, so another device can be chosen
  async function disconnect() {
    try {
      const result = await invoke<CommandResult>("disconnect_device");
      if (!result.success) throw new Error(result.message);
      await sync(false);
      scan();
    } catch {
      error = "No se pudo desconectar. Probá de nuevo.";
    }
  }

  // ---- State read from the device ----

  let applied: Record<string, string> = {};

  // `force` also undoes a control the user moved but the device rejected
  function applyStatus(s: Status, force = false) {
    const lost = connected && !s.device && s.waiting_for;
    waitingFor = s.waiting_for;
    // Keep the same objects so that effects only rerun on a real change
    if (s.device?.address !== connected?.address) {
      connected = s.device;
      applied = {};
      force = true;
      error = null;
      if (s.device && !s.capabilities?.live_state) resetSettings();
    }
    if (JSON.stringify(s.capabilities) !== JSON.stringify(capabilities)) capabilities = s.capabilities;
    if (lost) showSettings = false;
    if (s.live) applyLive(s.live, force);
  }

  // Only what changed, so a battery update cannot move a slider being dragged
  function applyLive(s: DeviceState, force: boolean) {
    liveState = s;
    const changed = (key: keyof DeviceState) => {
      const json = JSON.stringify(s[key]);
      const differs = force || applied[key] !== json;
      applied[key] = json;
      return differs;
    };
    if (changed("anc")) {
      ancMode = s.anc?.mode ?? null;
      if (s.anc?.mode === "ambient") {
        ambientLevel = s.anc.level;
        focusOnVoice = s.anc.focus_on_voice;
      }
    }
    if (changed("eq")) {
      eqPreset = s.eq?.preset ?? "";
      eqBands = s.eq?.bands ? [...s.eq.bands] : null;
    }
    if (changed("dsee")) dsee = s.dsee;
    if (changed("pause_when_removed")) pauseWhenRemoved = s.pause_when_removed;
    if (changed("touch")) touch = { left: s.touch?.left ?? "", right: s.touch?.right ?? "" };
  }

  // Models without live state do not report their settings
  function resetSettings() {
    ancMode = "off";
    eqPreset = "off";
    eqBands = null;
    dsee = false;
  }

  async function sync(refresh: boolean) {
    applyStatus(await invoke<Status>("get_status", { refresh }), true);
  }

  async function refresh() {
    isReading = true;
    error = null;
    try {
      if (live) await sync(true);
      else await fetchBattery();
    } catch (e) {
      error = String(e);
    }
    isReading = false;
  }

  async function fetchBattery() {
    try {
      batteryInfo = await invoke<BatteryInfo | null>("get_battery_status");
    } catch (e) {
      console.error(e);
    }
  }

  function every(ms: number, run: () => void) {
    run();
    const timer = setInterval(run, ms);
    return () => clearInterval(timer);
  }

  $effect(() => {
    if (!connected || !capabilities) return;
    if (live) return;
    batteryInfo = null;
    return every(30000, fetchBattery);
  });

  $effect(() => {
    if (connected) return every(2000, () => { if (!document.hidden) fetchMedia(); });
  });

  // ---- Settings ----

  let sent = 0;

  async function send(command: string, args: Record<string, unknown>) {
    if (!connected) return;
    const id = ++sent;
    error = null;
    let failure: string | null = null;
    try {
      const result = await invoke<CommandResult>(command, args);
      if (!result.success) failure = result.message;
    } catch (e) {
      failure = String(e);
    }
    // A newer change is on its way; its own reply will update the screen
    if (id !== sent) return;
    if (live) await sync(false).catch(console.error);
    if (failure && connected) error = failure;
  }

  function setAnc(mode: AncMode | null = ancMode) {
    ancMode = mode;
    const ambient = mode === "ambient";
    return send("set_anc_mode", {
      mode,
      level: ambient ? ambientLevel : null,
      focusOnVoice: ambient ? focusOnVoice : null,
    });
  }

  function setBands(bands: number[]) {
    // The fixed presets cannot be edited: the earbuds keep the curve in "manual"
    if (!EQ_CUSTOM.some(([id]) => id === eqPreset)) eqPreset = "manual";
    return send("set_custom_eq", { bassLevel: bands[0], bands: bands.slice(1) });
  }

  function setSpeakToChat() {
    return send("set_speak_to_chat", { enabled: speakToChat, sensitivity: speakSensitivity, timeout: speakTimeout });
  }

  // Arrow keys move between options, as in any radio group
  function modeKeys(e: KeyboardEvent, index: number) {
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
    if (!step) return;
    e.preventDefault();
    const next = (index + step + modes.length) % modes.length;
    const group = (e.currentTarget as HTMLElement).parentElement;
    group?.querySelectorAll("button")[next].focus();
    setAnc(modes[next].id);
  }

  // ---- Player ----

  async function fetchMedia() {
    try {
      media = await invoke<MediaState | null>("get_media_state");
    } catch {
      media = null;
    }
  }

  async function playback(action: "play" | "pause" | "next" | "prev") {
    if (media && (action === "play" || action === "pause")) media.playing = action === "play";
    try {
      const result = await invoke<CommandResult>("playback_control", { action });
      if (!result.success) error = result.message;
    } catch (e) {
      error = String(e);
    }
    setTimeout(fetchMedia, 500);
  }
</script>

{#snippet options(list: string[][])}
  {#each list as [value, label]}<option {value}>{label}</option>{/each}
{/snippet}

<div class="app">
  <header>
    {#if showSettings}
      <button class="icon-button back" onclick={() => (showSettings = false)} title="Volver" aria-label="Volver"><Icon name="back" /></button>
    {/if}
    <div class="title">
      <h1>{showSettings ? "Ajustes" : connected ? (capabilities?.model ?? connected.name) : "Sony Headphones"}</h1>
      <p class="hint status" class:ok={connected} aria-live="polite">
        {#if connected}{isReading ? "Leyendo auriculares…" : "Conectado"}{:else if waitingFor}Esperando{:else}Sin conexión{/if}
      </p>
    </div>
    {#if connected && !showSettings}
      <button class="icon-button" class:spinning={isReading} onclick={refresh} disabled={isReading} title="Actualizar" aria-label="Actualizar">
        <Icon name="refresh" />
      </button>
      <button class="icon-button" onclick={disconnect} title="Desconectar" aria-label="Desconectar">
        <Icon name="unlink" />
      </button>
    {/if}
    {#if !showSettings}
      <button class="icon-button" onclick={() => (showSettings = true)} title="Ajustes" aria-label="Ajustes"><Icon name="settings" /></button>
    {/if}
  </header>

  <main>
    {#if showSettings}
      <SettingsPanel />
    {:else if !connected}
      <section class="stage idle" aria-hidden="true">
        <div class="drawings">
          <div class="bud"><DeviceDrawing kind="left" level={100} {finish} /></div>
          <div class="case"><DeviceDrawing kind="case" level={100} {finish} /></div>
          <div class="bud"><DeviceDrawing kind="right" level={100} {finish} /></div>
        </div>
      </section>

      {#if !ready || waitingFor}
      <section class="pick">
        <h2>{waitingFor ? `Esperando a tus ${waitingFor}` : "Conectando…"}</h2>
        {#if waitingFor}
          <p class="hint">Se conectan solos apenas estén conectados a Windows. Sacalos del estuche y, si no aparecen, cerrá la app de Sony del celular.</p>
          <button class="again" onclick={disconnect}>Elegir otros auriculares</button>
        {/if}
      </section>
      {:else}
      <section class="pick">
        <h2>Elegí tus auriculares</h2>
        {#if devices.length}
          <ul>
            {#each devices as device (device.address)}
              <li>
                <button class="device-row" onclick={() => connect(device)} disabled={connectingTo !== null}>
                  <span class="row-text">
                    <span class="row-label">{device.name}</span>
                    <span class="hint">{connectingTo === device.address ? "Conectando, puede tardar unos segundos…" : device.address}</span>
                  </span>
                  <Icon name="chevron" size={18} />
                </button>
              </li>
            {/each}
          </ul>
        {:else if isScanning}
          <p class="hint">Buscando auriculares Sony cerca…</p>
          <div class="skeleton"></div>
        {:else if hasScanned}
          <p class="hint">
            No apareció ninguno. Sacalos del estuche y emparejalos en Configuración de Windows, Bluetooth y dispositivos. Después buscá de nuevo.
          </p>
        {/if}
        <button class={devices.length ? "again" : "primary"} onclick={scan} disabled={isScanning || connectingTo !== null}>
          {isScanning ? "Buscando…" : "Buscar de nuevo"}
        </button>
      </section>
      {/if}
    {:else}
      {#if capabilities?.dual_battery}
        <section class="stage" aria-label="Batería">
          <div class="drawings">
            {#each batteries as { kind, name, cell } (kind)}
              <div class={kind === "case" ? "case" : "bud"} class:low={cell && cell.level <= 20 && !cell.charging}>
                <div class="art"><DeviceDrawing {kind} level={cell?.level ?? null} {finish} /></div>
                <p class="level">
                  {#if cell}
                    {cell.level}%{#if cell.charging}<span class="bolt" role="img" aria-label="cargando"><Icon name="bolt" size={15} /></span>{/if}
                  {:else}
                    <span aria-hidden="true">–</span>
                  {/if}
                </p>
                <p class="hint">{name}{#if !cell}<br />{isReading ? "Leyendo…" : "Sin datos"}{:else if cell.level <= 20 && !cell.charging}<br /><span class="low-text">Batería baja</span>{/if}</p>
              </div>
            {/each}
          </div>
          <div class="finishes" role="group" aria-label="Color del dibujo">
            <button class="swatch black" aria-pressed={finish === "black"} onclick={() => setFinish("black")} title="Dibujo negro" aria-label="Dibujo negro"></button>
            <button class="swatch silver" aria-pressed={finish === "silver"} onclick={() => setFinish("silver")} title="Dibujo plateado" aria-label="Dibujo plateado"></button>
          </div>
        </section>
      {:else}
        <section class="stage single" aria-label="Batería">
          <p class="level">{batteryInfo ? `${batteryInfo.level}%` : "–"}</p>
          <p class="hint">Batería{batteryInfo?.charging ? ", cargando" : ""}</p>
        </section>
      {/if}

      <section>
        <h2>Control de ruido</h2>
        <div class="modes" class:four={live} role="radiogroup" aria-label="Control de ruido">
          {#each modes as mode, i}
            <button
              role="radio"
              aria-checked={ancMode === mode.id}
              tabindex={ancMode === mode.id || (i === 0 && !modes.some((m) => m.id === ancMode)) ? 0 : -1}
              onclick={() => setAnc(mode.id)}
              onkeydown={(e) => modeKeys(e, i)}
            >
              <Icon name={mode.icon} size={24} />
              {mode.label}
            </button>
          {/each}
        </div>
        {#if ancMode === "ambient"}
          <label class="ambient">
            <span class="between"><span class="row-label">Cuánto se escucha afuera</span><output>{ambientLevel}</output></span>
            <input
              class="slider" type="range" min="0" max={maxAmbient}
              bind:value={ambientLevel} onchange={() => setAnc()}
              style="--p: {(ambientLevel / maxAmbient) * 100}%"
            />
          </label>
          {#if capabilities?.supports_focus_on_voice !== false}
            <Switch checked={focusOnVoice} label="Priorizar voces" hint="Deja pasar más las conversaciones"
              onchange={(v) => { focusOnVoice = v; setAnc(); }} />
          {/if}
        {:else if ancMode === "wind"}
          <p class="hint note">Baja el ruido del viento en los micrófonos, para usar afuera.</p>
        {:else if ancMode === null && !isReading}
          <p class="hint note">Los auriculares no informaron el modo actual.</p>
        {/if}
      </section>

      <section>
        <h2>Sonido</h2>
        {#if capabilities?.supports_equalizer !== false}
          <div class="row">
            <label class="row-label" for="eq">Ecualizador</label>
            <select id="eq" class="select" bind:value={eqPreset} onchange={() => send("set_equalizer", { preset: eqPreset })}>
              {#if eqPreset === ""}<option value="" disabled>{isReading ? "Leyendo…" : "Sin datos"}</option>{/if}
              {#if eqPreset === "unknown"}<option value="unknown" disabled>Otro</option>{/if}
              <option value="off">Sin cambios</option>
              <optgroup label="Sonido">{@render options(EQ_SOUND)}</optgroup>
              {#if live}
                <optgroup label="Tus ajustes">{@render options(EQ_CUSTOM)}</optgroup>
              {:else}
                <optgroup label="Género">{@render options(EQ_GENRE)}</optgroup>
              {/if}
            </select>
          </div>
          {#if eqBands?.length === 6}
            <Equalizer bind:values={eqBands} onchange={setBands} />
            {#if !EQ_CUSTOM.some(([id]) => id === eqPreset)}
              <p class="hint after-eq">Si movés la curva, se guarda en Manual.</p>
            {/if}
          {/if}
        {/if}
        {#if capabilities?.supports_dsee !== false}
          <Switch
            checked={dsee === true}
            label={live ? "DSEE HX" : "DSEE Extreme"}
            hint={live && dsee === null && !isReading ? "No informaron si está activo" : "Mejora la música comprimida"}
            onchange={(v) => { dsee = v; send("set_dsee", { enabled: v }); }}
          />
        {/if}
        {#if !live}
          <label class="ambient">
            <span class="between"><span class="row-label">Volumen</span><output>{volume}</output></span>
            <input class="slider" type="range" min="0" max="30" bind:value={volume}
              onchange={() => send("set_volume", { level: volume })} style="--p: {(volume / 30) * 100}%" />
          </label>
        {/if}
        {#if capabilities?.supports_vpt}
          <div class="row">
            <label class="row-label" for="vpt">Envolvente</label>
            <select id="vpt" class="select" bind:value={vptPreset} onchange={() => send("set_vpt_preset", { preset: vptPreset })}>
              {@render options([["off", "Apagado"], ["outdoor", "Festival"], ["arena", "Estadio"], ["concert", "Sala de conciertos"], ["club", "Club"]])}
            </select>
          </div>
        {/if}
        {#if capabilities?.supports_sound_position}
          <div class="row">
            <label class="row-label" for="position">Posición del sonido</label>
            <select id="position" class="select" bind:value={soundPosition} onchange={() => send("set_sound_position", { position: soundPosition })}>
              {@render options([["off", "Apagado"], ["front", "Adelante"], ["front_left", "Adelante izquierda"], ["front_right", "Adelante derecha"], ["rear_left", "Atrás izquierda"], ["rear_right", "Atrás derecha"]])}
            </select>
          </div>
        {/if}
        {#if capabilities?.supports_speak_to_chat}
          <Switch checked={speakToChat} label="Hablar para conversar" hint="Pausa la música cuando hablás"
            onchange={(v) => { speakToChat = v; setSpeakToChat(); }} />
          {#if speakToChat}
            <div class="row">
              <label class="row-label" for="sensitivity">Sensibilidad</label>
              <select id="sensitivity" class="select" bind:value={speakSensitivity} onchange={setSpeakToChat}>
                {@render options([["low", "Baja"], ["medium", "Media"], ["high", "Alta"]])}
              </select>
            </div>
            <div class="row">
              <label class="row-label" for="timeout">Volver a la música</label>
              <select id="timeout" class="select" bind:value={speakTimeout} onchange={setSpeakToChat}>
                <option value={5}>A los 5 s</option>
                <option value={15}>A los 15 s</option>
                <option value={30}>A los 30 s</option>
                <option value={0}>Nunca</option>
              </select>
            </div>
          {/if}
        {/if}
      </section>

      {#if live}
        <section>
          <h2>Auriculares</h2>
          {#each [["left", "Toque izquierdo"], ["right", "Toque derecho"]] as const as [side, label]}
            <div class="row">
              <label class="row-label" for="touch-{side}">{label}</label>
              <select id="touch-{side}" class="select" bind:value={touch[side]} disabled={!touch.left}
                onchange={() => send("set_touch", { ...touch })}>
                {#if touch[side] === ""}<option value="" disabled>Sin datos</option>{/if}
                {#if touch[side] === "unknown"}<option value="unknown" disabled>Otro</option>{/if}
                {@render options(TOUCH)}
              </select>
            </div>
          {/each}
          <Switch checked={pauseWhenRemoved === true} label="Pausar al sacarte uno"
            hint={pauseWhenRemoved === null && !isReading ? "No informaron si está activo" : "La música sigue cuando te lo ponés"}
            onchange={(v) => { pauseWhenRemoved = v; send("set_pause_when_removed", { enabled: v }); }} />
          <div class="row">
            <span class="row-text">
              <span class="row-label">Apagar auriculares</span>
              <span class="hint">Se prenden al guardarlos y sacarlos del estuche</span>
            </span>
            <button class="plain" onclick={() => send("power_off", {})}>Apagar</button>
          </div>
        </section>
      {/if}
    {/if}
  </main>

  {#if error || connected}
  <div class="bottom">
    {#if error}
      <div class="error" role="alert">
        <p>{error}</p>
        <button class="icon-button" onclick={() => (error = null)} aria-label="Cerrar aviso"><Icon name="close" size={16} /></button>
      </div>
    {/if}
    {#if connected}
      <footer aria-label="Reproductor">
        <div class="track">
          <p class="row-label">{media ? media.title || "Reproduciendo en Windows" : "Nada en reproducción"}</p>
          <p class="hint">{media ? media.artist : "Poné música en esta PC"}</p>
        </div>
        <button class="icon-button" onclick={() => playback("prev")} disabled={!media} title="Anterior" aria-label="Anterior"><Icon name="prev" /></button>
        <button class="play" onclick={() => playback(media?.playing ? "pause" : "play")} disabled={!media}
          title={media?.playing ? "Pausar" : "Reproducir"} aria-label={media?.playing ? "Pausar" : "Reproducir"}>
          <Icon name={media?.playing ? "pause" : "play"} size={24} />
        </button>
        <button class="icon-button" onclick={() => playback("next")} disabled={!media} title="Siguiente" aria-label="Siguiente"><Icon name="next" /></button>
      </footer>
    {/if}
  </div>
  {/if}
</div>

<style>
  .app { display: flex; flex-direction: column; height: 100vh; }
  main { flex: 1; min-height: 0; overflow-y: auto; }
  main > section:not(.stage), header, footer { width: 100%; max-width: 560px; margin-inline: auto; padding-inline: 20px; }

  header { display: flex; align-items: center; gap: 4px; padding-block: 14px 12px; }
  .title { flex: 1; min-width: 0; }
  h1 { font-size: 19px; font-weight: 650; line-height: 1.25; }
  .status::before {
    content: ""; display: inline-block; width: 7px; height: 7px; margin-right: 7px; border-radius: 50%;
    background: var(--muted); vertical-align: 1px;
  }
  .status.ok::before { background: var(--good); }
  .spinning :global(svg) { animation: spin 900ms linear infinite; }
  @keyframes spin { to { rotate: 1turn; } }

  h2 { font-size: 15px; font-weight: 650; margin-block: 22px 10px; }
  main > section:last-child { padding-bottom: 20px; }

  /* Battery stage */
  .stage { position: relative; background: var(--stage); padding: 22px 16px 18px; }
  .drawings { display: flex; justify-content: center; align-items: flex-end; gap: 14px; }
  .drawings > div { text-align: center; }
  .bud { width: 92px; }
  .case { width: 150px; }
  .art { display: flex; align-items: flex-end; height: 128px; filter: drop-shadow(0 8px 10px #0004); }
  .case .art { padding-block: 24px 4px; }
  .level { margin-top: 12px; font-size: 22px; font-weight: 650; line-height: 1.2; font-variant-numeric: tabular-nums; }
  .bolt { display: inline-block; margin-left: 2px; color: var(--good); }
  .drawings .hint { min-height: 37px; }
  .low .level, .low-text { color: var(--danger); }
  .idle .bud, .idle .case { filter: drop-shadow(0 8px 10px #0004); }
  .idle .case { padding-bottom: 6px; }
  .single { text-align: center; }
  .single .level { margin: 0; font-size: 34px; }

  .finishes { position: absolute; top: 6px; right: 10px; display: flex; }
  .swatch { display: grid; place-items: center; width: 28px; height: 28px; border-radius: 50%; }
  .swatch::before {
    content: ""; width: 14px; height: 14px; border-radius: 50%; background: var(--c);
    border: 1px solid var(--muted);
  }
  .swatch.black { --c: #3a3532; }
  .swatch.silver { --c: #e4ddd5; }
  .swatch[aria-pressed="true"]::before { outline: 2px solid var(--accent); outline-offset: 2px; }

  /* Noise control */
  .modes { display: grid; grid-template-columns: repeat(3, 1fr); gap: 4px; padding: 4px; border-radius: 16px; background: var(--stage); }
  .modes button {
    display: flex; flex-direction: column; align-items: center; gap: 6px; padding: 12px 4px 10px;
    border-radius: 12px; font-weight: 550; color: var(--muted);
  }
  .modes button:hover { background: var(--hover); color: var(--text); }
  .modes button[aria-checked="true"] { background: var(--accent); color: var(--on-accent); }
  .modes.four { grid-template-columns: repeat(4, 1fr); }
  .modes.four button { font-size: 13px; }
  .after-eq { margin-bottom: 8px; }
  .back { margin-left: -10px; }
  .plain { height: 38px; padding-inline: 16px; border: 1px solid var(--line); border-radius: 10px; background: var(--raised); font-weight: 550; }
  .plain:hover { background: var(--hover); }
  .ambient { display: block; padding-block: 14px 4px; }
  .between { display: flex; justify-content: space-between; margin-bottom: 4px; }
  output { font-weight: 650; font-variant-numeric: tabular-nums; }
  .note { margin-top: 10px; }

  /* Device list */
  .pick li + li { border-top: 1px solid var(--line); }
  .device-row {
    display: flex; align-items: center; justify-content: space-between; width: calc(100% + 24px); margin-inline: -12px;
    padding: 12px; border-radius: 10px; text-align: left; color: var(--text);
  }
  .device-row:hover:not(:disabled) { background: var(--hover); }
  .pick .primary { margin-top: 18px; }
  .again { margin-top: 12px; color: var(--accent); font-weight: 600; text-underline-offset: 3px; }
  .again:hover:not(:disabled) { text-decoration: underline; }
  .skeleton { height: 44px; margin-top: 12px; border-radius: 10px; background: var(--stage); animation: breathe 1.4s ease-in-out infinite alternate; }
  @keyframes breathe { to { opacity: 0.45; } }

  /* Bottom: messages and player */
  .bottom { background: var(--raised); border-top: 1px solid var(--line); }
  .error { display: flex; align-items: center; gap: 8px; padding: 10px 12px 10px 20px; background: var(--danger-bg); color: var(--danger); }
  .error p { flex: 1; }
  .error .icon-button { color: inherit; }
  footer { display: flex; align-items: center; gap: 6px; padding-block: 12px; }
  .track { flex: 1; min-width: 0; }
  .track p { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  .play { display: grid; place-items: center; width: 46px; height: 46px; border-radius: 50%; background: var(--accent); color: var(--on-accent); }
  .play:hover:not(:disabled) { background: color-mix(in oklab, var(--accent) 88%, var(--text)); }
</style>
