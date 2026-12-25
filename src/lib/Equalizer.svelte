<script lang="ts">
  // Clear Bass followed by five bands, 0-20 (10 is flat)
  interface Props {
    values: number[];
    onchange: (values: number[]) => void;
  }
  let { values = $bindable(), onchange }: Props = $props();

  const BANDS = [["400", "400 Hz"], ["1k", "1 kHz"], ["2.5k", "2,5 kHz"], ["6.3k", "6,3 kHz"], ["16k", "16 kHz"]];
  // Same geometry as the vertical sliders: 132px tall with a 20px thumb
  const y = (v: number) => 122 - v * 5.6;
  const signed = (v: number) => (v > 10 ? `+${v - 10}` : `${v - 10}`);

  // Smooth line through the bands, extended flat to both edges
  let line = $derived.by(() => {
    const p = values.slice(1).map((v, i) => [10 + i * 20, y(v)]);
    const curve = p.slice(1).reduce((d, [x, py], i) => `${d} C${p[i][0] + 10} ${p[i][1]} ${x - 10} ${py} ${x} ${py}`, "");
    return `M0 ${p[0][1]} L10 ${p[0][1]}${curve} L100 ${p[4][1]}`;
  });
</script>

<div class="eq" role="group" aria-label="Curva del ecualizador">
  <div class="plot">
    <svg viewBox="0 0 100 132" preserveAspectRatio="none" aria-hidden="true">
      <path class="grid" d="M0 10h100M0 66h100M0 122h100" />
      <path class="area" d="{line} L100 66 L0 66 Z" />
      <path class="line" d={line} />
    </svg>
    {#each BANDS as [, name], i}
      <input type="range" min="0" max="20" bind:value={values[i + 1]} onchange={() => onchange([...values])}
        aria-label={name} aria-valuetext={signed(values[i + 1])} />
    {/each}
  </div>
  <div class="labels" aria-hidden="true">
    {#each BANDS as [short], i}
      <span><b>{signed(values[i + 1])}</b>{short}</span>
    {/each}
  </div>
  <label class="bass">
    <span class="between"><span class="row-label">Clear Bass</span><output>{signed(values[0])}</output></span>
    <input class="slider" type="range" min="0" max="20" bind:value={values[0]} onchange={() => onchange([...values])}
      aria-valuetext={signed(values[0])} style="--p: {values[0] * 5}%" />
  </label>
</div>

<style>
  .eq { padding-block: 6px 8px; }
  .plot { position: relative; display: grid; grid-template-columns: repeat(5, 1fr); height: 132px; border-radius: 12px; background: var(--stage); overflow: hidden; }
  svg { position: absolute; inset: 0; width: 100%; height: 100%; }
  path { vector-effect: non-scaling-stroke; }
  .grid { stroke: var(--line); stroke-width: 1; }
  .area { fill: var(--accent); opacity: 0.18; }
  .line { fill: none; stroke: var(--accent); stroke-width: 2.5; stroke-linejoin: round; }
  .plot input {
    appearance: none; position: relative; writing-mode: vertical-lr; direction: rtl;
    justify-self: center; width: 44px; height: 132px; margin: 0; background: none; cursor: ns-resize;
  }
  .plot input::-webkit-slider-runnable-track { background: none; }
  .plot input::-webkit-slider-thumb {
    appearance: none; width: 20px; height: 20px; border-radius: 50%;
    background: light-dark(#fff, #f5f0ec); border: 5px solid var(--accent); box-shadow: 0 1px 4px #0005;
  }
  .plot input:focus-visible { outline-offset: -3px; border-radius: 12px; }
  .labels { display: grid; grid-template-columns: repeat(5, 1fr); margin-top: 6px; text-align: center; font-size: 12px; color: var(--muted); }
  .labels span { display: flex; flex-direction: column; line-height: 1.35; }
  b { font-weight: 650; font-variant-numeric: tabular-nums; color: var(--text); }
  .bass { display: block; padding-top: 12px; }
  .between { display: flex; justify-content: space-between; margin-bottom: 2px; }
  output { font-weight: 650; font-variant-numeric: tabular-nums; }
</style>
