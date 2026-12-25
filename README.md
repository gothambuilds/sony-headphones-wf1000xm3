# Sony Headphones

App de escritorio para controlar auriculares Sony por Bluetooth desde Windows, sin el celular. Está pensada y probada para los **WF-1000XM3**.

<p align="center">
  <img src="docs/principal.png" alt="Pantalla principal: batería de cada auricular y del estuche, y control de ruido" width="32%">
  <img src="docs/ecualizador.png" alt="Ecualizador de cinco bandas con Clear Bass" width="32%">
  <img src="docs/ajustes.png" alt="Ajustes: conexión, avisos, inicio con Windows y atajo de teclado" width="32%">
</p>

## Qué hace

- **Batería** de cada auricular y del estuche, con aviso de Windows al llegar al 20 %.
- **Control de ruido:** cancelación, sonido ambiente con nivel y prioridad de voces, reducción de viento o apagado.
- **Ecualizador:** los modos de Sony y una curva manual de cinco bandas más Clear Bass.
- **DSEE HX**, función táctil de cada lado, pausa al sacarte un auricular y apagado desde la PC.
- **Reproductor:** pausa y cambia lo que esté sonando en Windows.
- **Conexión directa** a los últimos auriculares usados, sin buscarlos cada vez.
- **Junto al reloj:** nivel de batería y cambio rápido de modo.
- **Opcional:** atajo de teclado global para cambiar el modo de ruido, inicio con Windows y seguir abierta en segundo plano.

Los controles muestran lo que informan los auriculares, y los cambios se confirman volviendo a leerlos.

## Instalar

1. Descargá el instalador de la carpeta [`instalador`](instalador) y ejecutalo. Si ya tenés una versión anterior, la reemplaza sola.
2. Emparejá los auriculares en Windows, en **Configuración > Bluetooth y dispositivos**.
3. Abrí la app y elegilos. La próxima vez se conecta sola.

El instalador no está firmado, así que Windows puede mostrar el aviso de SmartScreen. Si preferís, podés [compilarlo vos](#compilar).

Los auriculares aceptan un solo programa de control a la vez: si no se conectan, cerrá la app de Sony del celular.

## Compatibilidad

| Modelo | Estado |
|---|---|
| WF-1000XM3 | Probado con auriculares reales, en Windows 11 |
| WF-1000XM4, WF-1000XM5 | Sin probar en esta versión |
| WH-1000XM3, XM4, XM5, XM6 | Sin probar en esta versión |

La lectura de los ajustes, la curva manual, la reducción de viento, la función táctil, la pausa automática, el apagado y el atajo solo están disponibles en los WF-1000XM3.

El código para Linux viene del proyecto original y no se probó. En macOS la conexión Bluetooth no está implementada.

## Compilar

Necesitás:

- [Bun](https://bun.sh)
- [Rust](https://rustup.rs)
- Visual Studio Build Tools, con **Desarrollo para el escritorio con C++**

```bash
bun install
bun run tauri dev                      # desarrollo
bun run tauri build --bundles nsis     # instalador
```

El instalador queda en `src-tauri/target/release/bundle/nsis`.

Para las comprobaciones:

```bash
bun run check
cd src-tauri && cargo test --lib
```

## Cómo está organizado

| Ruta | Contenido |
|---|---|
| `src/` | Interfaz (Svelte 5, TypeScript y Tailwind) |
| `src-tauri/src/lib.rs` | Comandos, bandeja e inicio de la app (Tauri 2) |
| `src-tauri/src/background.rs` | Conexión automática y avisos de batería |
| `src-tauri/src/media.rs` | Reproductor de Windows |
| `src-tauri/src/bluetooth/` | Conexión Bluetooth RFCOMM de cada sistema |
| `src-tauri/src/protocol/` | Protocolo de Sony; los WF-1000XM3 están en `wf1000xm3.rs` |
| `src-tauri/installer-hooks.nsh` | Actualización automática del instalador |

## Créditos

- Basado en [ibatra/sony-headphones-client](https://github.com/ibatra/sony-headphones-client), de ishaan, publicado con licencia MIT.
- [Gadgetbridge](https://codeberg.org/Freeyourgadget/Gadgetbridge): referencia del protocolo de los WF-1000XM3.
- [mos9527/SonyHeadphonesClient](https://github.com/mos9527/SonyHeadphonesClient): referencia del protocolo en el proyecto original.

Proyecto no oficial, sin relación con Sony. Sony y los nombres de sus productos son marcas de sus dueños.

## Licencia

MIT
