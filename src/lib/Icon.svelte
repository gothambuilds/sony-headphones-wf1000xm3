<script module lang="ts">
  // One stroke style for every icon: 24px grid, 1.75 stroke, round joins.
  const paths = {
    nc: "M4 12h1.500M18.500 12H20M8 8v8M12 5v3M12 16v3M16 8v8M4 4l16 16",
    ambient: "M4 10v4M8 7v10M12 4v16M16 7v10M20 10v4",
    off: "M12 4v8M7.500 6.800a7.500 7.500 0 1 0 9 0",
    refresh: "M20 11a8 8 0 0 0-14.300-4L4 9M4 4v5h5M4 13a8 8 0 0 0 14.300 4L20 15M20 20v-5h-5",
    unlink: "M9 12h6M9 7H7a5 5 0 0 0 0 10h2M15 7h2a5 5 0 0 1 3.500 8.500M4 3l17 17",
    close: "M6 6l12 12M18 6L6 18",
    wind: "M3 9h11a2.500 2.500 0 1 0-2.500-2.500M3 13h15a2.500 2.500 0 1 1-2.500 2.500M3 17h7a2 2 0 1 1-2 2",
    settings: "M4 7h9M17 7h3M4 17h3M11 17h9M15 5v4M9 15v4",
    back: "M15 5l-7 7 7 7",
    chevron: "M9 5l7 7-7 7",
    bolt: "M13 3L5 14h6l-1 7 8-11h-6z",
  };
  const solid = {
    play: "M8 5.200v13.600a.8.8 0 0 0 1.200.7l10.800-6.800a.8.8 0 0 0 0-1.400L9.200 4.500a.8.8 0 0 0-1.200.7z",
    pause: "M7.500 5h2.500a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1H7.500a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1zM14 5h2.500a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1H14a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1z",
    next: "M5 6.300v11.400a.8.8 0 0 0 1.200.7l8.800-5.700a.8.8 0 0 0 0-1.400L6.200 5.600a.8.8 0 0 0-1.200.7zM17 5h2v14h-2z",
    prev: "M19 6.300v11.400a.8.8 0 0 1-1.200.7L9 12.700a.8.8 0 0 1 0-1.400l8.800-5.700a.8.8 0 0 1 1.200.7zM5 5h2v14H5z",
  };
  export type IconName = keyof typeof paths | keyof typeof solid;
</script>

<script lang="ts">
  let { name, size = 20 }: { name: IconName; size?: number } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 24 24" aria-hidden="true">
  {#if name in solid}
    <path d={solid[name as keyof typeof solid]} fill="currentColor" />
  {:else}
    <path
      d={paths[name as keyof typeof paths]}
      fill="none"
      stroke="currentColor"
      stroke-width="1.75"
      stroke-linecap="round"
      stroke-linejoin="round"
    />
  {/if}
</svg>
