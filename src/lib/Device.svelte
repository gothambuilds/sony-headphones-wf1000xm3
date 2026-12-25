<script lang="ts">
  // Drawing of an earbud or the case. The part above the battery level is dimmed.
  interface Props {
    kind: "left" | "right" | "case";
    level: number | null;
    finish: "black" | "silver";
  }
  let { kind, level, finish }: Props = $props();
  const id = $props.id();

  const isCase = $derived(kind === "case");
  const box = $derived(isCase ? { w: 210, h: 140, top: 12, bottom: 130 } : { w: 130, h: 180, top: 10, bottom: 172 });
  const fillY = $derived(box.bottom - ((box.bottom - box.top) * (level ?? 0)) / 100);
</script>

{#snippet bud()}
  <g transform={kind === "right" ? "translate(130 0) scale(-1 1)" : ""}>
    <g transform="rotate(-16 65 90)">
      <!-- ear tip, seen behind the body -->
      <path class="tip" d="M88 104c14-3 27 4 30 16 3 13-6 24-19 25-10 1-18-4-21-12z" />
      <path class="tip-edge" d="M104 107c7 5 10 13 8 22-1 6-4 11-9 14" />
      <!-- body -->
      <rect x="30" y="12" width="62" height="150" rx="31" fill="url(#{id}-body)" />
      <path class="sheen" d="M37 48c0-15 9-27 22-30" />
      <path class="shade" d="M85 122c0 16-8 28-20 33" />
      <!-- touch pad -->
      <circle cx="61" cy="46" r="23" fill="url(#{id}-pad)" />
      <circle class="pad-edge" cx="61" cy="46" r="23" />
      <!-- microphone -->
      <rect x="51" y="84" width="20" height="7" rx="3.5" fill="url(#{id}-copper)" />
      <circle class="hole" cx="61" cy="87.5" r="1.7" />
    </g>
  </g>
{/snippet}

{#snippet box3d()}
  <rect x="12" y="30" width="186" height="98" rx="42" fill="url(#{id}-body)" />
  <!-- lid -->
  <path d="M12 66v-8c0-26 19-44 45-44h96c26 0 45 18 45 44v8z" fill="url(#{id}-copper)" />
  <path class="lid-sheen" d="M30 40c6-10 16-15 29-15h70" />
  <path class="seam" d="M12 66h186" />
  <rect class="led" x="98" y="78" width="14" height="4" rx="2" class:on={(level ?? 0) > 0} />
  <path class="shade" d="M50 119h110" />
{/snippet}

<svg viewBox="0 0 {box.w} {box.h}" class="device {finish}" aria-hidden="true">
  <defs>
    <linearGradient id="{id}-body" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" class="b1" /><stop offset=".45" class="b2" /><stop offset="1" class="b3" />
    </linearGradient>
    <linearGradient id="{id}-pad" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" class="p1" /><stop offset="1" class="p2" />
    </linearGradient>
    <linearGradient id="{id}-copper" x1="0" y1="0" x2=".7" y2="1">
      <stop offset="0" stop-color="#f0bd9d" /><stop offset=".5" stop-color="#cf8d69" /><stop offset="1" stop-color="#9c5d3e" />
    </linearGradient>
    <clipPath id="{id}-level">
      <rect class="level" x="0" width={box.w} height={box.h} style="y: {fillY}px" />
    </clipPath>
  </defs>
  <g class="empty">{#if isCase}{@render box3d()}{:else}{@render bud()}{/if}</g>
  <g clip-path="url(#{id}-level)">{#if isCase}{@render box3d()}{:else}{@render bud()}{/if}</g>
</svg>

<style>
  .device { display: block; width: 100%; height: 100%; overflow: visible; }
  .black { --b1: #77716d; --b2: #45403d; --b3: #262220; --p1: #5d5753; --p2: #2f2b29; --tip: #37322f; --line: #8f8782; }
  .silver { --b1: #fbf8f4; --b2: #dcd5cd; --b3: #a89f96; --p1: #eee8e1; --p2: #bfb6ad; --tip: #c9c1b9; --line: #ffffff; }
  .b1 { stop-color: var(--b1); } .b2 { stop-color: var(--b2); } .b3 { stop-color: var(--b3); }
  .p1 { stop-color: var(--p1); } .p2 { stop-color: var(--p2); }
  .tip { fill: var(--tip); }
  .tip-edge, .sheen, .shade, .lid-sheen, .pad-edge, .seam { fill: none; stroke-linecap: round; }
  .tip-edge { stroke: var(--line); stroke-opacity: 0.3; stroke-width: 2; }
  .sheen { stroke: var(--line); stroke-opacity: 0.6; stroke-width: 3; }
  .shade { stroke: var(--line); stroke-opacity: 0.22; stroke-width: 2.5; }
  .pad-edge { stroke: var(--line); stroke-opacity: 0.35; stroke-width: 1; }
  .lid-sheen { stroke: #fff; stroke-opacity: 0.55; stroke-width: 3; }
  .seam { stroke: #000; stroke-opacity: 0.35; stroke-width: 2; stroke-linecap: butt; }
  .hole { fill: #2a1509; }
  .led { fill: #0006; }
  .led.on { fill: #8fe0a4; }
  .empty { opacity: 0.32; }
  .level { transition: y 600ms cubic-bezier(0.16, 1, 0.3, 1); }
</style>
