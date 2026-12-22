# DSTForge

**Español** | [English](README.en.md)

**v2.2.1** — Suite de optimización y diagnóstico para Windows 10/11, 100% offline.

**Novedades en v2.2.1:**
- Catálogo de apps recomendadas en bandas horizontales de ancho completo por categoría para pantallas anchas.
- i18n desacoplado en JSON embebido y validado en Rust, con errores estructurados del backend y menú de la bandeja del sistema en vivo (`ES/EN`).
- Instantánea «Antes / Después» en *Resumen* (`dstforge_snapshots.json`).
- Cachés opt-in de desarrollo y gaming (Cargo y Steam `_CommonRedist`) y salud de batería en portátiles.
- Verificación de firma Authenticode 100% offline en *Inicio de Windows* (`WinVerifyTrust`).
- CI automático en GitHub Actions (`windows-latest`), `direccion_local` en puertos TCP y pulido visual/responsive.

Repositorio: [https://github.com/megatrondst/DSTForge](https://github.com/megatrondst/DSTForge)

App de escritorio escrita en **Rust** con **Tauri v2**, que arranca un micro-servidor local
(**axum**, escuchando en `127.0.0.1:0`, puerto efímero) como backend de toda la lógica.
El resultado es un binario autocontenido, sin dependencias externas ni conexión a internet,
con efecto **Acrylic nativo** logrado vía FFI directo (`dwmapi`/`user32`), sin librerías
de terceros como `window-vibrancy`.

## Características

- **Windows 10/11**, binario autocontenido y 100% offline.
- **Interfaz bilingüe ES/EN** con cambio en caliente, incluyendo mensajes de error del backend y menú de la bandeja del sistema en vivo.
- **Dos modos de uso**: *Normal* (interfaz simplificada) y *Avanzado* (todas las herramientas).
- **Escaneo de solo lectura**: DSTForge nunca modifica tus archivos al analizar.
- **Tweaks reversibles**: todo cambio aplicable se puede deshacer.

## Pestañas

| Pestaña | Contenido |
|---|---|
| **Resumen** | Estado general del sistema, resumen del escaneo, instantánea «Antes / Después» y acciones sugeridas. |
| **Limpieza** | Análisis y limpieza de archivos temporales, basura del sistema y cachés opt-in de desarrollo/gaming. |
| **Sistema** | Información detallada de hardware, salud de batería, servicios, inicio con firma Authenticode offline y ajustes del SO. |
| **Actualizaciones** | Búsqueda e instalación de actualizaciones de Windows y winget. |
| **Aplicaciones y juegos** | Inventario de programas instalados y gestión de aplicaciones/juegos. |
| **Carpetas y archivos** | Escaneo en profundidad de carpetas y análisis de ocupación de disco *(modo Avanzado)*. |
| **Red** | Diagnóstico y ajuste de la configuración de red *(modo Avanzado)*. |
| **Ajustes** | Idioma, modo de interfaz, preferencias y restablecimiento de tweaks. |

## Arquitectura

Backend en Rust (`src-tauri/src/`), organizado en 20 módulos:

| Módulo | Responsabilidad |
|---|---|
| `main.rs` | Arranque de Tauri, registro de comandos y ventana. |
| `server.rs` | Micro-servidor axum local (`127.0.0.1:0`) y rutas HTTP. |
| `api_common.rs` | Utilidades y tipos compartidos por la API interna. |
| `api_limpieza.rs` | Endpoints de escaneo y limpieza de temporales. |
| `scan.rs` | Motor de escaneo de carpetas y discos (solo lectura). |
| `sistema.rs` | Información del sistema: SO, hardware, servicios, inicio. |
| `procesos.rs` | Listado y gestión de procesos. |
| `almacenamiento.rs` | Análisis de uso de almacenamiento y discos. |
| `actualizaciones.rs` | Integración con Windows Update y winget. |
| `ajustes.rs` | Tweaks del sistema (reversibles) y registro. |
| `red.rs` | Diagnóstico y configuración de red. |
| `diagnostico.rs` | Pruebas y diagnósticos (incluye WINSAT/SMART). |
| `winsat.rs` | Evaluación de rendimiento con `winsat`. |
| `nvme_smart.rs` | Lectura de datos SMART de discos NVMe. |
| `reportes.rs` | Generación de informes y reportes. |
| `instantaneas.rs` | Instantáneas «Antes / Después» del resumen e historial `dstforge_snapshots.json`. |
| `tareas.rs` | Listado y gestión del Programador de tareas de Windows. |
| `versiones.rs` | Comprobación manual de versiones en GitHub Releases. |
| `config.rs` | Configuración persistente de la aplicación. |
| `ui_prefs.rs` | Preferencias de interfaz (idioma, modo, bandeja, etc.). |

El vigésimo módulo, `dwm` (FFI directo a `dwmapi.dll`/`user32.dll` para el
tema oscuro y el efecto Acrylic), vive inline en `main.rs` por eso no tiene
archivo propio.

## Qué toca red y cuándo

DSTForge es **100 % offline por defecto**: nada sale a internet al arrancar ni
en segundo plano. Las únicas acciones manuales/opt-in que consultan la red son:

| Acción | Destino | Cuándo |
|---|---|---|
| Comprobar versiones de la app | GitHub Releases (`api.github.com`) | Manual: botón «Comprobar actualizaciones» en *Ajustes*. |
| Buscar/actualizar apps (winget) | Microsoft (winget/Windows Update) | Manual: «Buscar actualizaciones» en *Actualizaciones*. |
| Descargar AMDNR Launcher | GitHub (releases del repo oficial) | Manual: botón de descarga en *Actualizaciones*. |
| Tests de red (DNS, estabilidad, tracert) | Servidores DNS/Internet | Manual: acciones en la pestaña *Red*. |
| IP pública en reportes (`api.ipify.org`) | Internet | Solo con opt-in explícito `incluir_ip_publica=1` al generar el reporte; por defecto se omite (`omitido_offline`). |

## Desarrollo

Requisitos: [Rust](https://rustup.rs) (stable), [Node.js](https://nodejs.org) y el
[SDK de Tauri v2](https://tauri.app/start/prerequisites/).

```bash
cd src-tauri

# Ejecutar en desarrollo
cargo run

# Ejecutar la batería de tests
cargo test --bin dstforge

# Compilar el binario de producción
cargo build --release --bin dstforge

# Generar el instalador de Windows
cargo tauri build
```

## Verificación de descargas (SHA-256)

Comprueba la integridad del instalador descargado antes de ejecutarlo:

```powershell
Get-FileHash DSTForge_2.2.1_x64-setup.exe -Algorithm SHA256
```

## Privacidad

- **Sin telemetría**: DSTForge no envía datos a ningún sitio. Todo ocurre en tu equipo.
- **Única salida opcional a internet**: la comprobación de versiones en *Ajustes* es
  **manual** (nunca al iniciar ni en segundo plano) y solo consulta GitHub Releases.
- **Escaneo de solo lectura**: el análisis nunca modifica ni borra archivos.
- **Tweaks reversibles**: cada ajuste aplicado queda registrado y se puede revertir
  desde la pestaña *Ajustes*.
- El micro-servidor local solo escucha en `127.0.0.1` (bucle de retorno), inaccesible
  desde la red.

## Licencia

Distribuido bajo la licencia [MIT](LICENSE). © 2026 megatrondst.

## Aviso sobre marcas registradas

Los iconos incluidos en `assets/static/icons/` son marcas registradas de sus respectivos
propietarios. Se distribuyen únicamente con fines de identificación de aplicaciones y juegos
dentro de DSTForge; no conceden ninguna licencia sobre dichas marcas.
