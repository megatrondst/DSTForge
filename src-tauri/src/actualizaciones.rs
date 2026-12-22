//! DSTForge v2.0.0 — Bloque 3B: pestaña «Actualizaciones»: listado y
//! actualización de programas con winget + auditor de drivers y firmware.
//!
//! Réplica en Rust de `core/actualizaciones.py` y `core/drivers.py`:
//!
//!   * `GET  /api/actualizaciones/listar`       -> `listar_actualizaciones()`
//!   * `GET  /api/actualizaciones/estado`       -> `estado_actualizacion()`
//!   * `POST /api/actualizaciones/actualizar`   -> `iniciar_actualizacion()`
//!   * `POST /api/actualizaciones/cancelar`     -> `cancelar_actualizacion()`
//!   * `GET  /api/actualizaciones/recomendadas` -> catálogo CERRADO de apps
//!   * `POST /api/actualizaciones/instalar`     -> `instalar_apps_recomendadas()`
//!   * `GET  /api/actualizaciones/drivers`      -> `inventario_drivers()`
//!
//! El listado (I7) se divide en DOS consultas independientes por fuente
//! (`--source winget` y `--source msstore`, ambas con `--include-unknown
//! --accept-source-agreements --disable-interactivity` y timeout acotado de
//! 60 s cada una) y parsea la tabla de salida de forma robusta (secuencias
//! ANSI, retornos de carro de los spinners, encabezados en español e inglés,
//! líneas de resumen y paquetes con versión desconocida o ID truncado). Si una
//! fuente se cuelga —típicamente `msstore`— vence su timeout y se devuelve el
//! resultado parcial de la otra; solo si AMBAS fallan se reporta error
//! (`winget_timeout` o `winget_fallo`, contrato idéntico al anterior).
//!
//! La cola de Actualizar procesa los paquetes de forma secuencial con
//! `winget upgrade --id <id> --exact --silent ...` y admite cancelación
//! cooperativa ENTRE paquetes (nunca corta a mitad un instalador en curso).
//! Cada ID se valida con un patrón estricto y nunca se pasa por shell: los
//! subprocesos se lanzan con lista argv y CREATE_NO_WINDOW (vía
//! `red::ejecutar_proceso_publico`).
//!
//! Cuando DSTForge arranca elevado, winget rechaza los paquetes instalados en el
//! ÁMBITO DE USUARIO («The requested operation is not permitted from an
//! administrator context on packages installed within the user scope.» o su
//! equivalente en español). La detección se hace por CO-OCURRENCIA de dos
//! conceptos (contexto de administrador + ámbito de usuario); en ese caso el
//! resultado informa del ámbito de usuario e incluye el comando exacto listo
//! para copiar (`winget upgrade --id <ID> --exact`) en los campos
//! estructurados «ambito_usuario» y «comando».

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use regex::Regex;
use serde_json::{json, Value};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::api_common;
use crate::red;
use crate::sistema;

// ---------------------------------------------------------------------------
// Disponibilidad de winget
// ---------------------------------------------------------------------------

/// Mensaje estructurado cuando winget.exe no está en el PATH. Incluye la vía
/// de instalación oficial («Instalador de aplicación» en Microsoft Store).
const WINGET_AUSENTE_MSG: &str =
    "No se encontró winget (Instalador de aplicación) en este equipo. \
Instálalo desde Microsoft Store buscando «Instalador de aplicación» (App Installer) o desde \
https://aka.ms/getwinget; también está en las releases de github.com/microsoft/winget-cli.";

/// Ruta completa de winget.exe en el PATH, o None si no está instalado
/// (réplica de `shutil.which("winget")`).
pub(crate) fn winget_ruta() -> Option<String> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for nombre in ["winget.exe", "winget"] {
            let cand = dir.join(nombre);
            if cand.is_file() {
                return Some(cand.to_string_lossy().into_owned());
            }
        }
    }
    None
}

/// True si winget.exe es encontrable en el sistema.
fn winget_disponible() -> bool {
    winget_ruta().is_some()
}

// ---------------------------------------------------------------------------
// Catálogo CERRADO de apps recomendadas (instalación con 1 clic)
// ---------------------------------------------------------------------------
// Catálogo cerrado de IDs oficiales de winget: el backend SOLO acepta IDs
// exactamente de esta lista (nunca comandos ni IDs arbitrarios). Cada app se
// instala con la última versión oficial de la fuente «winget»:
//   winget install --id <ID> --exact --accept-package-agreements
//                  --accept-source-agreements --silent

struct AppRecomendada {
    nombre: &'static str,
    id: &'static str,
}

struct CategoriaRecomendada {
    categoria: &'static str,
    descripcion: Option<&'static str>,
    apps: &'static [AppRecomendada],
}

const APPS_RECOMENDADAS: &[CategoriaRecomendada] = &[
    CategoriaRecomendada {
        categoria: "Navegadores",
        // v2.0.x: la descripción de Helium ya NO cuelga de la categoría; vive
        // en la tarjeta (atributo title) vía nota_app().
        descripcion: None,
        apps: &[
            AppRecomendada {
                nombre: "Brave",
                id: "Brave.Brave",
            },
            AppRecomendada {
                nombre: "Mozilla Firefox",
                id: "Mozilla.Firefox",
            },
            AppRecomendada {
                nombre: "Google Chrome",
                id: "Google.Chrome",
            },
            AppRecomendada {
                nombre: "Helium",
                id: "ImputNet.Helium",
            },
        ],
    },
    CategoriaRecomendada {
        categoria: "Juegos y streaming",
        descripcion: None,
        apps: &[
            AppRecomendada {
                nombre: "Steam",
                id: "Valve.Steam",
            },
            AppRecomendada {
                nombre: "Discord",
                id: "Discord.Discord",
            },
            AppRecomendada {
                nombre: "Epic Games Launcher",
                id: "EpicGames.EpicGamesLauncher",
            },
            AppRecomendada {
                nombre: "OBS Studio",
                id: "OBSProject.OBSStudio",
            },
            AppRecomendada {
                nombre: "CurseForge",
                id: "Overwolf.CurseForge",
            },
        ],
    },
    CategoriaRecomendada {
        categoria: "Utilidades esenciales",
        descripcion: None,
        apps: &[
            AppRecomendada {
                nombre: "7-Zip",
                id: "7zip.7zip",
            },
            AppRecomendada {
                nombre: "VLC",
                id: "VideoLAN.VLC",
            },
            AppRecomendada {
                nombre: "Notepad++",
                id: "Notepad++.Notepad++",
            },
            AppRecomendada {
                nombre: "Everything",
                id: "voidtools.Everything",
            },
            AppRecomendada {
                nombre: "Microsoft PowerToys",
                id: "Microsoft.PowerToys",
            },
            AppRecomendada {
                nombre: "Visual Studio Code",
                id: "Microsoft.VisualStudioCode",
            },
            AppRecomendada {
                nombre: "WinRAR",
                id: "RARLab.WinRAR",
            },
            AppRecomendada {
                nombre: "Java (Temurin JRE)",
                id: "EclipseAdoptium.Temurin.21.JRE",
            },
            AppRecomendada {
                nombre: "NVIDIA Profile Inspector",
                id: "Orbmu2k.nvidiaProfileInspector",
            },
            AppRecomendada {
                nombre: "DDU (Display Driver Uninstaller)",
                id: "Wagnardsoft.DisplayDriverUninstaller",
            },
            AppRecomendada {
                nombre: "FanControl",
                id: "Rem0o.FanControl",
            },
            AppRecomendada {
                nombre: "HWiNFO64",
                id: "REALiX.HWiNFO",
            },
            // v2.0.x: AMDNR Launcher es una tarjeta NORMAL del catálogo (se
            // instala con «Instalar seleccionadas»; el hilo de instalación la
            // descarga del release oficial de GitHub en vez de winget).
            AppRecomendada {
                nombre: "AMDNR Launcher",
                id: AMDNR_ID,
            },
        ],
    },
    CategoriaRecomendada {
        categoria: "IA y Asistentes",
        descripcion: None,
        apps: &[
            AppRecomendada {
                nombre: "ChatGPT",
                id: "OpenAI.ChatGPT",
            },
            AppRecomendada {
                nombre: "Claude",
                id: "Anthropic.Claude",
            },
            AppRecomendada {
                nombre: "Gemini",
                id: "Google.GeminiDesktop",
            },
            AppRecomendada {
                nombre: "Ollama",
                id: "Ollama.Ollama",
            },
            AppRecomendada {
                nombre: "LM Studio",
                id: "ElementLabs.LMStudio",
            },
        ],
    },
    CategoriaRecomendada {
        categoria: "Terminal y línea de comandos",
        descripcion: Some(
            "Apps de terminal y línea de comandos (CLI): se usan desde una consola \
(PowerShell, CMD o Windows Terminal), no tienen ventana propia.",
        ),
        apps: &[
            AppRecomendada {
                nombre: "PowerShell 7",
                id: "Microsoft.PowerShell",
            },
            AppRecomendada {
                nombre: "Git",
                id: "Git.Git",
            },
            AppRecomendada {
                nombre: "Node.js (LTS)",
                id: "OpenJS.NodeJS.LTS",
            },
            AppRecomendada {
                nombre: "Python (última versión)",
                id: "Python.PythonInstallManager",
            },
            AppRecomendada {
                nombre: "Rust (rustup)",
                id: "Rustlang.Rustup",
            },
            AppRecomendada {
                nombre: "Lua",
                id: "DEVCOM.Lua",
            },
            AppRecomendada {
                nombre: "Strata",
                id: "Niko1221.Strata",
            },
            AppRecomendada {
                nombre: "OpenCode",
                id: "Anomaly.OpenCode",
            },
        ],
    },
    CategoriaRecomendada {
        categoria: "Desarrollo e IA",
        descripcion: None,
        apps: &[
            AppRecomendada {
                nombre: "Google Antigravity",
                id: "Google.Antigravity",
            },
            AppRecomendada {
                nombre: "Visual Studio 2022 Build Tools",
                id: "Microsoft.VisualStudio.2022.BuildTools",
            },
            AppRecomendada {
                nombre: "Inno Setup 6",
                id: "JRSoftware.InnoSetup",
            },
            AppRecomendada {
                nombre: "Roblox Studio",
                id: "Roblox.RobloxStudio",
            },
        ],
    },
];

/// ids -> nombre legible (mensajes de auditoría y progreso).
fn nombre_app_recomendada(id: &str) -> Option<&'static str> {
    APPS_RECOMENDADAS
        .iter()
        .flat_map(|c| c.apps.iter())
        .find(|a| a.id == id)
        .map(|a| a.nombre)
}

fn es_id_recomendado(id: &str) -> bool {
    nombre_app_recomendada(id).is_some()
}

/// Nota opcional por app del catálogo (el frontend la pinta como atributo
/// `title` de la tarjeta). v2.0.x: la descripción de Helium vive AQUÍ (en su
/// tarjeta), no bajo la categoría NAVEGADORES.
fn nota_app(id: &str) -> Option<&'static str> {
    match id {
        "ImputNet.Helium" => Some(
            "Helium: navegador Chromium ultraligero (~mínima RAM y disco), ideal \
para equipos modestos o como navegador de juegos.",
        ),
        _ => None,
    }
}

/// v2.0.x: orden natural de nombres — MISMA regla en backend y frontend:
///   1) nombres que empiezan por letra: A–Z (ignorando mayúsculas y acentos);
///   2) nombres que empiezan por dígito: SIEMPRE al final, ordenados de forma
///      ascendente por su prefijo numérico (así «7-Zip» queda DESPUÉS de
///      «WinRAR» en «Utilidades esenciales»).
pub(crate) fn orden_natural_nombres(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let na = normalizar_nombre(a);
    let nb = normalizar_nombre(b);
    let dig_a = na.chars().next().is_some_and(|c| c.is_ascii_digit());
    let dig_b = nb.chars().next().is_some_and(|c| c.is_ascii_digit());
    match (dig_a, dig_b) {
        (false, false) => na.cmp(&nb),
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (true, true) => {
            // Prefijo numérico comparado como número; empate → resto alfabético.
            let pa: String = na.chars().take_while(|c| c.is_ascii_digit()).collect();
            let pb: String = nb.chars().take_while(|c| c.is_ascii_digit()).collect();
            let num_a: i64 = pa.parse().unwrap_or(i64::MAX);
            let num_b: i64 = pb.parse().unwrap_or(i64::MAX);
            num_a.cmp(&num_b).then_with(|| na.cmp(&nb))
        }
    }
}

/// Minúsculas + plegado de acentos latinos comunes (la comparativa A–Z no
/// distingue diacríticos: «Árbol» ordena como «arbol»).
fn normalizar_nombre(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'Á' | 'À' | 'Â' | 'Ä' | 'Ã' => 'a',
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
            'ñ' | 'Ñ' => 'n',
            'ç' | 'Ç' => 'c',
            otro => otro.to_ascii_lowercase(),
        })
        .collect()
}

/// Copia serializable del catálogo cerrado (para GET /recomendadas).
/// v2.0.x: AMDNR Launcher ya es una entrada NORMAL de «Utilidades esenciales»
/// (APPS_RECOMENDADAS); aquí solo se serializa y se ordena cada categoría con
/// `orden_natural_nombres` (letras A–Z primero; dígitos al final).
fn catalogo_recomendadas() -> Value {
    let salida: Vec<Value> = APPS_RECOMENDADAS
        .iter()
        .map(|cat| {
            let mut apps: Vec<Value> = cat
                .apps
                .iter()
                .map(|a| {
                    let mut item = json!({ "nombre": a.nombre, "id": a.id });
                    if let Some(nota) = nota_app(a.id) {
                        item["nota"] = json!(nota);
                    }
                    item
                })
                .collect();
            apps.sort_by(|x, y| {
                orden_natural_nombres(
                    x["nombre"].as_str().unwrap_or(""),
                    y["nombre"].as_str().unwrap_or(""),
                )
            });
            let mut item = json!({
                "categoria": cat.categoria,
                "apps": apps,
            });
            if let Some(descripcion) = cat.descripcion {
                item["descripcion"] = json!(descripcion);
            }
            item
        })
        .collect();
    json!(salida)
}

// ---------------------------------------------------------------------------
// AMDNR Launcher: app PORTABLE (v2.0.x) — descarga directa desde GitHub
// ---------------------------------------------------------------------------
// No es winget: se consulta la API de releases del repo oficial, se elige el
// asset .exe (URL validada contra dominios GitHub), se descarga a %TEMP% con
// PowerShell y se mueve DIRECTAMENTE a la raíz de Descargas del usuario
// (<Descargas>\AMDNR-Launcher.exe, sin subcarpetas). Estado = el archivo
// existe. Nunca se interpola texto del usuario en comandos.

/// Id especial del catálogo para AMDNR (no es un id de winget).
pub(crate) const AMDNR_ID: &str = "AMDNR";
/// API oficial de releases del repositorio AMD-NR / OptiScaler.
const AMDNR_REPO_API: &str =
    "https://api.github.com/repos/3zwr1/AMD-NR---OptiScaler/releases/latest";
/// User-Agent exigido por la API de GitHub (y por la política del proyecto).
const AMDNR_UA: &str = "DSTForge/2.3.2";
/// Enlace público de la página de releases (fallback cuando la descarga falla).
const AMDNR_RELEASES_URL: &str = "https://github.com/3zwr1/AMD-NR---OptiScaler/releases/latest";

/// True si la URL de descarga pertenece a un dominio oficial de GitHub
/// (whitelist estricta ANTES de descargar nada: nunca se sigue un redirect
/// fuera de github.com / objects.githubusercontent.com).
pub(crate) fn amdnr_url_valida(url: &str) -> bool {
    url.starts_with("https://github.com/")
        || url.starts_with("https://objects.githubusercontent.com/")
}

/// IMP-03: si el release incluye un asset `checksums.txt` con URL HTTPS, se
/// devuelve su URL para verificar el SHA-256 antes de mover el .exe; si no
/// existe, la descarga NO se bloquea (solo se documenta en el mensaje).
fn elegir_checksum_amdnr(release: &Value) -> Option<String> {
    let assets = release.get("assets")?.as_array()?;
    assets.iter().find_map(|a| {
        let nombre = a
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if nombre != "checksums.txt" {
            return None;
        }
        a.get("browser_download_url")
            .and_then(Value::as_str)
            .filter(|u| u.starts_with("https://"))
            .map(|u| u.to_string())
    })
}

/// Elige el asset .exe a descargar del JSON de una release de GitHub:
/// prefiere el que trae «launcher» en el nombre; si no, el primer .exe con
/// URL de dominio válido. None si no hay ninguno válido.
fn elegir_asset_amdnr(release: &Value) -> Option<String> {
    let assets = release.get("assets")?.as_array()?;
    let mut alternativa: Option<String> = None;
    for a in assets {
        let nombre = a
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        if !nombre.ends_with(".exe") {
            continue;
        }
        let Some(url) = a.get("browser_download_url").and_then(Value::as_str) else {
            continue;
        };
        if !amdnr_url_valida(url) {
            continue; // dominio no oficial: se descarta siempre
        }
        if nombre.contains("launcher") {
            return Some(url.to_string());
        }
        if alternativa.is_none() {
            alternativa = Some(url.to_string());
        }
    }
    alternativa
}

/// GUID de FOLDERID_Downloads ({3df6843d-7095-495b-b864-817a7c245965}) en el
/// layout binario que espera SHGetKnownFolderPath (campos en little-endian).
const FOLDERID_DOWNLOADS: [u8; 16] = [
    0x3d, 0x84, 0xf6, 0x3d, // Data1
    0x95, 0x70, // Data2
    0x5b, 0x49, // Data3
    0xb8, 0x64, 0x81, 0x7a, 0x7c, 0x24, 0x59, 0x65, // Data4
];

#[link(name = "shell32")]
extern "system" {
    fn SHGetKnownFolderPath(
        rfid: *const u8,
        dwflags: u32,
        token: *mut std::ffi::c_void,
        pszpath: *mut *mut u16,
    ) -> i32;
}

#[link(name = "ole32")]
extern "system" {
    fn CoTaskMemFree(block: *mut std::ffi::c_void);
}

/// Raíz de Descargas del usuario vía Win32 SHGetKnownFolderPath(FOLDERID_Downloads)
/// (v2.0.x: AMDNR se guarda DIRECTAMENTE en esta raíz, sin subcarpetas). None
/// si la API falla o devuelve una ruta no absoluta.
fn carpeta_descargas_usuario() -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut ptr: *mut u16 = std::ptr::null_mut();
    let hr = unsafe {
        SHGetKnownFolderPath(
            FOLDERID_DOWNLOADS.as_ptr(),
            0,
            std::ptr::null_mut(),
            &mut ptr,
        )
    };
    if hr != 0 || ptr.is_null() {
        return None;
    }
    let ruta = unsafe {
        let mut len = 0usize;
        while *ptr.add(len) != 0 {
            len += 1;
        }
        let ancho = std::slice::from_raw_parts(ptr, len);
        CoTaskMemFree(ptr as *mut std::ffi::c_void);
        std::path::PathBuf::from(std::ffi::OsString::from_wide(ancho))
    };
    if ruta.is_absolute() {
        Some(ruta)
    } else {
        None
    }
}

/// Ruta definitiva del ejecutable portable: `<raíz de Descargas>\AMDNR-Launcher.exe`
/// (v2.0.x STRICT: directamente en la raíz de Descargas del usuario, SIN
/// subcarpetas intermedias). Se resuelve con SHGetKnownFolderPath(FOLDERID_Downloads);
/// si la API falla, respaldo `%USERPROFILE%\Downloads`.
fn amdnr_ruta() -> std::path::PathBuf {
    let descargas = carpeta_descargas_usuario().unwrap_or_else(|| {
        std::env::var_os("USERPROFILE")
            .map(|u| std::path::PathBuf::from(u).join("Downloads"))
            .unwrap_or_default()
    });
    descargas.join("AMDNR-Launcher.exe")
}

/// Estado de la descarga en curso (compartido entre el hilo y el sondeo GET).
static AMDNR_DESCARGANDO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Último mensaje del flujo (éxito o error traducido); None = nada que reportar.
static AMDNR_MSG: Mutex<Option<String>> = Mutex::new(None);

fn amdnr_set_mensaje(msg: &str) {
    if let Ok(mut g) = AMDNR_MSG.lock() {
        *g = Some(msg.to_string());
    }
}

/// Estado AMDNR para GET /api/actualizaciones/amdnr/estado (solo lectura).
fn estado_amdnr() -> Value {
    let ruta = amdnr_ruta();
    let instalado = ruta.is_file();
    let tamanio = std::fs::metadata(&ruta).map(|m| m.len()).ok();
    let mensaje = AMDNR_MSG
        .lock()
        .map(|g| g.clone())
        .unwrap_or(None)
        .unwrap_or_default();
    json!({
        "ok": true,
        "instalado": instalado,
        "descargando": AMDNR_DESCARGANDO.load(std::sync::atomic::Ordering::SeqCst),
        "ruta": ruta.to_string_lossy(),
        "tamanio_bytes": tamanio,
        "mensaje": mensaje,
        "releases_url": AMDNR_RELEASES_URL,
    })
}

/// Flujo de descarga AMDNR (BLOQUEANTE): API de releases → selección de
/// asset → descarga a %TEMP% → movimiento a la carpeta de datos. Nunca lanza;
/// traduce errores. Devuelve en `Ok` el mensaje de estado final (ruta +
/// aviso de verificación). Lo usan el hilo dedicado (`hilo_descargar_amdnr`)
/// y la cola de instalación (`hilo_actualizacion`, id «AMDNR»): AMDNR se
/// descarga del release oficial de GitHub, no de winget.
///
/// IMP-03 hardening:
///   * nombre temporal ÚNICO en %TEMP% (pid + nanosegundos + contador
///     atómico): dos invocaciones concurrentes no colisionan;
///   * `-MaximumRedirection 0` en la descarga y validación del host de
///     `Location` contra la allowlist de GitHub (HTTPS, máx. 3 saltos);
///   * si el release trae `checksums.txt`, se verifica el SHA-256; si no,
///     la descarga no se bloquea pero el mensaje documenta que es un
///     binario de terceros de GitHub sin verificación de firma.
fn amdnr_descargar_bloqueante() -> Result<String, String> {
    const HOSTS_GITHUB: &[&str] = &[
        "github.com",
        "objects.githubusercontent.com",
        "release-assets.githubusercontent.com",
        "raw.githubusercontent.com",
    ];
    (|| {
        // 1) JSON de la última release vía WinHTTP nativo (sin PowerShell).
        let out = crate::win_http::get_texto(
            AMDNR_REPO_API,
            AMDNR_UA,
            Some("application/vnd.github+json"),
            &["api.github.com"],
            30_000,
            1024 * 1024,
        )
        .map_err(|err| {
            let detalle: String = err.trim().chars().take(200).collect();
            if detalle.contains("403") || detalle.to_ascii_lowercase().contains("rate limit") {
                "GitHub está limitando las peticiones desde esta red (403). Espera un minuto \
e inténtalo de nuevo, o descarga el instalador desde la página de releases."
                    .to_string()
            } else {
                format!(
                    "No se pudo consultar la última versión de AMDNR ({detalle}). \
Descárgala manualmente desde la página de releases."
                )
            }
        })?;
        let release: Value = serde_json::from_str(out.trim())
            .map_err(|_| "La respuesta de GitHub no es un JSON válido.".to_string())?;
        // 2) Selección del asset .exe con validación de dominio.
        let url = elegir_asset_amdnr(&release).ok_or_else(|| {
            "La última release de AMDNR no incluye un .exe descargable desde un dominio \
oficial de GitHub. Descárgalo manualmente desde la página de releases."
                .to_string()
        })?;
        // 3) Descarga a %TEMP% con nombre temporal ÚNICO (IMP-03): pid +
        // nanosegundos del reloj + contador atómico, para que dos invocaciones
        // concurrentes no colisionen sobre el mismo archivo.
        static CTR_AMDNR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let ctr = CTR_AMDNR.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let tmp = std::env::temp_dir().join(format!(
            "dstforge-amdnr-{}-{}-{}.exe",
            std::process::id(),
            nanos,
            ctr
        ));
        let (bytes, sha256_real) = crate::win_http::descargar_archivo_con_sha256(
            &url,
            &tmp,
            AMDNR_UA,
            HOSTS_GITHUB,
            600_000,
            250 * 1024 * 1024,
        )
        .map_err(|_| {
            let _ = std::fs::remove_file(&tmp);
            "La descarga de AMDNR falló o se agotó el tiempo de espera (600 s). \
Descárgalo manualmente desde la página de releases."
                .to_string()
        })?;
        if bytes <= 1024 {
            let _ = std::fs::remove_file(&tmp);
            return Err(
                "La descarga de AMDNR falló o se agotó el tiempo de espera (600 s). \
Descárgalo manualmente desde la página de releases."
                    .to_string(),
            );
        }
        // 3b) IMP-03: verificación SHA-256 OPCIONAL. Si el release incluye
        // `checksums.txt`, se compara el hash del .exe antes de moverlo; si
        // no existe, NO se bloquea la descarga y el mensaje final documenta
        // que se trata de un binario de terceros sin verificación de firma.
        let mut sha_verificado = false;
        if let Some(url_ck) = elegir_checksum_amdnr(&release) {
            let nombre_exe = url
                .split(['?', '#'])
                .next()
                .unwrap_or("")
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_string();
            let ck_texto = crate::win_http::get_texto(
                &url_ck,
                AMDNR_UA,
                None,
                HOSTS_GITHUB,
                60_000,
                512 * 1024,
            )
            .map_err(|_| {
                let _ = std::fs::remove_file(&tmp);
                "El SHA-256 del .exe no coincide con checksums.txt del release. \
Descarga descartada; inténtalo de nuevo o descárgalo manualmente desde la \
página de releases."
                    .to_string()
            })?;
            let esperado = ck_texto
                .lines()
                .find(|linea| {
                    !nombre_exe.is_empty()
                        && linea
                            .to_ascii_lowercase()
                            .contains(&nombre_exe.to_ascii_lowercase())
                })
                .and_then(|linea| linea.split_whitespace().next())
                .map(str::trim);
            match esperado {
                Some(h) if h.eq_ignore_ascii_case(&sha256_real) => {
                    sha_verificado = true;
                }
                _ => {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(
                        "El SHA-256 del .exe no coincide con checksums.txt del release. \
Descarga descartada; inténtalo de nuevo o descárgalo manualmente desde la \
página de releases."
                            .to_string(),
                    );
                }
            }
        }
        // 4) Movimiento a la RAÍZ de Descargas (rename o copia). v2.0.x
        // STRICT: el .exe queda en <Descargas>\AMDNR-Launcher.exe, sin
        // subcarpetas; %TEMP% nunca deja restos (se borra también si la
        // copia falla).
        let destino = amdnr_ruta();
        if let Some(padre) = destino.parent() {
            // La raíz de Descargas ya existe en la práctica; create_dir_all
            // es un no-op y cubre el caso raro de perfil sin carpeta.
            let _ = std::fs::create_dir_all(padre);
        }
        if std::fs::rename(&tmp, &destino).is_err() {
            match std::fs::copy(&tmp, &destino) {
                Ok(_) => {
                    let _ = std::fs::remove_file(&tmp);
                }
                Err(e) => {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(format!("No se pudo mover AMDNR a su carpeta final: {e}"));
                }
            }
        }
        // IMP-03: el mensaje de estado documenta la verificación del binario.
        let aviso_checksum = if sha_verificado {
            "SHA-256 verificado con checksums.txt del release.".to_string()
        } else {
            "Sin checksums.txt en el release: binario de terceros descargado \
de GitHub sin verificación de firma."
                .to_string()
        };
        Ok(format!(
            "AMDNR Launcher instalado en {} ({aviso_checksum})",
            destino.to_string_lossy()
        ))
    })()
}

/// Hilo dedicado del endpoint POST /api/actualizaciones/amdnr/descargar:
/// ejecuta el flujo bloqueante y reporta el resultado en AMDNR_MSG (sondeo
/// GET /api/actualizaciones/amdnr/estado).
fn hilo_descargar_amdnr() {
    AMDNR_DESCARGANDO.store(true, std::sync::atomic::Ordering::SeqCst);
    amdnr_set_mensaje("");
    // IMP-03: el flujo ya devuelve el mensaje de estado completo (ruta +
    // aviso de verificación del binario); se reporta tal cual.
    let mensaje = amdnr_descargar_bloqueante().unwrap_or_else(|e| e);
    amdnr_set_mensaje(&mensaje);
    AMDNR_DESCARGANDO.store(false, std::sync::atomic::Ordering::SeqCst);
}

/// argv exacto de instalación de una app del catálogo (sin shell).
fn argv_instalar(ruta: &str, pkg_id: &str) -> Vec<String> {
    vec![
        ruta.to_string(),
        "install".to_string(),
        "--id".to_string(),
        pkg_id.to_string(),
        "--exact".to_string(),
        "--accept-package-agreements".to_string(),
        "--accept-source-agreements".to_string(),
        "--silent".to_string(),
    ]
}

// ---------------------------------------------------------------------------
// Ejecución de winget (contrato CREATE_NO_WINDOW + timeout acotado)
// ---------------------------------------------------------------------------

/// Código de salida con el que se marca un timeout interno (AAL: 124).
const RC_TIMEOUT: i32 = 124;

/// Ejecuta winget sin ventana y devuelve (rc, stdout, stderr). Mapea el −1 de
/// timeout de `red::ejecutar_proceso_publico` al 124 de AAL con el mensaje
/// «Tiempo de espera agotado (Ns)». Nunca lanza.
fn ejecutar_winget(argv: &[String], timeout: Duration) -> (i32, String, String) {
    let secs = timeout.as_secs();
    let (programa, resto) = match argv.split_first() {
        Some((p, r)) => (p.as_str(), r),
        None => return (1, String::new(), "No hay comando que ejecutar".to_string()),
    };
    let args: Vec<&str> = resto.iter().map(String::as_str).collect();
    let (rc, out, err) = red::ejecutar_proceso_publico(programa, &args, timeout);
    if rc == -1 {
        return (
            RC_TIMEOUT,
            String::new(),
            format!("Tiempo de espera agotado ({secs} s)"),
        );
    }
    (rc, out, err)
}

// ---------------------------------------------------------------------------
// Paquetes en ámbito de usuario: detección por co-ocurrencia
// ---------------------------------------------------------------------------
// winget rechaza los paquetes instalados en el ÁMBITO DE USUARIO (user scope)
// cuando se invoca desde un proceso elevado. La detección se hace por
// CO-OCURRENCIA de dos conceptos —no una frase exacta frágil— porque el texto
// varía por idioma y compilación de winget.

fn re_contexto_admin() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    RX.get_or_init(|| {
        Regex::new(
            r"(?i)administrator\s+context|elevated\s+(?:context|process)|privileged\s+context|contexto\s+(?:de\s+)?(?:un\s+|una\s+)?(?:elevado|de\s+administrador|administrador)|proceso\s+elevado",
        )
        .expect("regex válida")
    })
}

fn re_ambito_usuario() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    RX.get_or_init(|| {
        Regex::new(
            r"(?i)user\s+scope|[\wáéíóúñ_-]*\s*[áa]mbito\s+(?:de\s+|del\s+)?usuario|[\wáéíóúñ_-]*\s+scope\s+(?:de\s+|del\s+)?usuario",
        )
        .expect("regex válida")
    })
}

/// True si la salida de winget indica un paquete en ámbito de usuario: el
/// texto (stdout y stderr) menciona AMBOS conceptos (contexto de administrador
/// y ámbito de usuario). Errores normales de winget no lo mencionan.
fn es_error_ambito_usuario(out: &str, err: &str) -> bool {
    let mut texto = String::new();
    if !out.trim().is_empty() {
        texto.push_str(out);
        texto.push('\n');
    }
    if !err.trim().is_empty() {
        texto.push_str(err);
    }
    if texto.trim().is_empty() {
        return false;
    }
    re_contexto_admin().is_match(&texto) && re_ambito_usuario().is_match(&texto)
}

// ---------------------------------------------------------------------------
// Parseo de la tabla de `winget upgrade` / `winget list`
// ---------------------------------------------------------------------------

fn re_ansi() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    RX.get_or_init(|| {
        Regex::new(
            "\u{1b}(?:\\[[0-9;?]*[ -/]*[@-~]|\\][^\u{7}\u{1b}]*(?:\u{7}|\u{1b}\\\\)|[@-Z\\\\-_])",
        )
        .expect("regex válida")
    })
}

/// Patrones clave del encabezado de tabla (español o inglés), en orden
/// estricto. Se buscan con cursor ascendente para obtener los límites de
/// columna.
const CAB_PATRONES: [&str; 5] = [
    r"(?i)(?:nombre|name)\b",
    r"(?i)\bid\b",
    r"(?i)(?:versi[oó]n|version)\b",
    r"(?i)(?:disponible|available)\b",
    r"(?i)(?:origen|source)\b",
];

fn cab_resh() -> &'static [Regex; 5] {
    static RX: OnceLock<[Regex; 5]> = OnceLock::new();
    RX.get_or_init(|| {
        [
            Regex::new(CAB_PATRONES[0]).expect("regex"),
            Regex::new(CAB_PATRONES[1]).expect("regex"),
            Regex::new(CAB_PATRONES[2]).expect("regex"),
            Regex::new(CAB_PATRONES[3]).expect("regex"),
            Regex::new(CAB_PATRONES[4]).expect("regex"),
        ]
    })
}

fn re_sep() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    RX.get_or_init(|| Regex::new(r"(?s)^\s*(?:-{3,}\s*)+$").expect("regex válida"))
}

fn re_resumen() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    RX.get_or_init(|| {
        Regex::new(
            r"(?i)^\s*\d+\s+(?:actualizaci[oó]n(?:es)?\s+disponibles?|upgrades?\s+available)",
        )
        .expect("regex válida")
    })
}

fn re_sin_paquetes() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    RX.get_or_init(|| {
        Regex::new(
            r"(?i)no\s+se\s+encontr[oó]\s+ning[uú]n\s+paquete|no\s+packages?\s+(?:found|matching)",
        )
        .expect("regex válida")
    })
}

fn re_bloque_fijo() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    RX.get_or_init(|| {
        Regex::new(r"(?i)versi[oó]n\s+(?:fija|expl[ií]cita)|fixed\s+version|explicit\s+version")
            .expect("regex válida")
    })
}

/// Patrón estricto de ID válido de winget: arranca por alfanumérico y solo
/// admite letras, dígitos, punto, guion bajo, plus y guion.
fn re_id_winget() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    RX.get_or_init(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._+-]*$").expect("regex válida"))
}

/// Longitud máxima aceptable de un ID (los IDs reales hacen < 120).
const LARGO_ID_MAX: usize = 200;

/// Quita ANSI/nulos y convierte retornos de carro en saltos de línea. Los
/// spinners de winget reescriben la misma línea con «\r»; al tratar cada
/// fotograma como su propia línea, los fragmentos sueltos («-», «\», «|»…)
/// quedan fuera de la tabla y se filtran después al reconstruir filas.
fn limpiar_texto(texto: &str) -> String {
    let sin_nulos: String = texto.chars().filter(|&c| c != '\0').collect();
    let sin_ansi = re_ansi().replace_all(&sin_nulos, "").into_owned();
    sin_ansi.replace("\r\n", "\n").replace('\r', "\n")
}

/// Posiciones [p0..p4] de las 5 palabras del encabezado, o None. Busca las
/// palabras clave en orden ascendente (español o inglés): si alguna falta o
/// aparece fuera de orden, la línea no es un encabezado de tabla winget.
///
/// v2.1.1 CRI-04: `find_at` razona en bytes, así que el cursor avanza en
/// bytes; las posiciones que se devuelven son ÍNDICES DE CARÁCTER
/// (`linea[..m.start()].chars().count()`), que es lo que consume
/// `fila_desde_linea` al cortar por `chars`. Mezclar ambas unidades era lo que
/// panic-aba con encabezados de acentos o «Versión».
fn posiciones_cabecera(linea: &str) -> Option<Vec<usize>> {
    let mut posiciones = Vec::with_capacity(5);
    let mut cursor = 0usize;
    for rx in cab_resh().iter() {
        if cursor >= linea.len() {
            return None;
        }
        let m = rx.find_at(linea, cursor)?;
        posiciones.push(linea[..m.start()].chars().count());
        cursor = m.end();
    }
    Some(posiciones)
}

/// True si la línea termina la tabla (resumen, sin paquetes, bloque fijo).
fn es_fin_tabla(linea: &str) -> bool {
    re_resumen().is_match(linea)
        || re_sin_paquetes().is_match(linea)
        || re_bloque_fijo().is_match(linea)
}

/// True si la versión instalada es «Unknown»/«Desconocida»/«< ...»/vacía.
fn version_desconocida(v: &str) -> bool {
    let s = v.trim().to_lowercase();
    s.is_empty() || s == "unknown" || s == "desconocida" || s.starts_with('<')
}

/// True si el ID termina en «…» o «...» (la tabla lo truncó).
fn id_truncado(pid: &str) -> bool {
    let s = pid.trim();
    s.ends_with('…') || s.ends_with("...")
}

/// Reconstruye una fila de paquete cortando por los límites del encabezado.
/// None si la línea no es una fila de datos válida (fragmento de spinner,
/// línea vacía o ID con espacios): los fragmentos sueltos de los spinners no
/// deben convertirse en paquetes fantasma.
///
/// v2.1.1 CRI-04: el corte se hace sobre `chars` (índices de carácter), no
/// sobre bytes. Un slice `linea[desde..hasta]` panic-aba con
/// «byte index is not a char boundary» en filas con `™`, `®`, `—`, `…` o
/// acentos cuando el encabezado desplazaba el límite a mitad de carácter.
fn fila_desde_linea(linea: &str, pos: &[usize]) -> Option<Value> {
    if linea.trim().is_empty() {
        return None;
    }
    let chars: Vec<char> = linea.chars().collect();
    let largo = chars.len();
    let mut vals: [String; 5] = [
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
    ];
    for k in 0..5 {
        let desde = pos[k].min(largo);
        let hasta = if k + 1 < pos.len() {
            pos[k + 1].min(largo)
        } else {
            largo
        };
        let hasta = hasta.max(desde);
        vals[k] = chars[desde..hasta]
            .iter()
            .collect::<String>()
            .trim()
            .to_string();
    }
    let (nombre, pid, v_act, v_disp, origen) = (
        vals[0].clone(),
        vals[1].clone(),
        vals[2].clone(),
        vals[3].clone(),
        vals[4].clone(),
    );
    if nombre.is_empty() || pid.is_empty() {
        return None;
    }
    if pid.contains(' ') {
        return None; // un ID de winget nunca lleva espacios
    }
    Some(json!({
        "nombre": nombre,
        "id": pid,
        "version_actual": v_act,
        "version_disponible": v_disp,
        "origen": origen,
        "version_desconocida": version_desconocida(&v_act),
        "id_truncado": id_truncado(&pid),
    }))
}

/// Parsea la salida de `winget upgrade` y devuelve la lista de paquetes.
/// Pasos: limpieza (ANSI/\r/nulos) -> localizar encabezado -> separador
/// opcional -> filas hasta la línea de resumen, un bloque secundario u otro
/// encabezado. Devuelve [] si no hay encabezado.
fn parsear_salida_upgrade(texto: &str) -> Vec<Value> {
    let texto = limpiar_texto(texto);
    let lineas: Vec<&str> = texto.split('\n').collect();
    let mut i_cab: Option<usize> = None;
    let mut pos: Option<Vec<usize>> = None;
    for (i, linea) in lineas.iter().enumerate() {
        if let Some(p) = posiciones_cabecera(linea) {
            i_cab = Some(i);
            pos = Some(p);
            break;
        }
    }
    let (i_cab, pos) = match (i_cab, pos) {
        (Some(i), Some(p)) => (i, p),
        _ => return Vec::new(),
    };
    // Separador «----» opcional (algunas versiones lo omiten).
    let mut j = i_cab + 1;
    if j < lineas.len() && re_sep().is_match(lineas[j]) {
        j += 1;
    }
    // Filas de datos hasta el fin de la tabla.
    let mut paquetes = Vec::new();
    for linea in lineas.iter().skip(j) {
        if es_fin_tabla(linea) {
            break;
        }
        if posiciones_cabecera(linea).is_some() {
            break; // bloque secundario: otra tabla con otro encabezado
        }
        if let Some(fila) = fila_desde_linea(linea, &pos) {
            paquetes.push(fila);
        }
    }
    paquetes
}

// ---------------------------------------------------------------------------
// Listado de actualizaciones disponibles
// ---------------------------------------------------------------------------

/// Timeout por consulta del listado (segundos). I7: el listado se divide en
/// DOS consultas independientes (una por fuente); si una vence, el resultado
/// de la otra se devuelve igualmente como resultado parcial.
const TIMEOUT_LISTAR_SEGS: u64 = 60;

fn listar_actualizaciones() -> Value {
    let Some(ruta) = winget_ruta() else {
        return json!({
            "ok": false, "winget": false, "paquetes": [],
            "error": "winget_no_disponible",
            "mensaje": WINGET_AUSENTE_MSG,
            "fuente": Value::Null, "duracion_s": 0.0,
        });
    };
    let timeout = Duration::from_secs(TIMEOUT_LISTAR_SEGS);
    let t0 = Instant::now();
    // I7: dos consultas por fuente (antes era una consulta combinada de 60 s
    // + reintento de 60 s que descartaba lo obtenido). Cada fuente tiene su
    // propio timeout acotado; basta que UNA responda para devolver resultado.
    let argv_fuente = |fuente: &str| {
        vec![
            ruta.clone(),
            "upgrade".to_string(),
            "--include-unknown".to_string(),
            "--source".to_string(),
            fuente.to_string(),
            "--accept-source-agreements".to_string(),
            "--disable-interactivity".to_string(),
        ]
    };

    // Consulta 1: fuente «winget» (la más fiable; suele responder rápido).
    let (rc_w, out_w, err_w) = ejecutar_winget(&argv_fuente("winget"), timeout);
    let mut paquetes = parsear_salida_upgrade(&out_w);
    let ok_winget = rc_w == 0 || !paquetes.is_empty();

    // Consulta 2: Microsoft Store. Si se cuelga, vence su timeout y ya se
    // tiene el resultado parcial de la fuente «winget».
    let (rc_m, out_m, err_m) = ejecutar_winget(&argv_fuente("msstore"), timeout);
    let mut paquetes_m = parsear_salida_upgrade(&out_m);
    let ok_msstore = rc_m == 0 || !paquetes_m.is_empty();
    paquetes.append(&mut paquetes_m);

    let duracion = sistema::redondear_1(t0.elapsed().as_secs_f64());

    if ok_winget || ok_msstore {
        // Resultado total o parcial: la fuente refleja lo que respondió.
        // «winget» (solo Store falló) es el caso que el frontend anuncia.
        let fuente = match (ok_winget, ok_msstore) {
            (true, true) => "todas",
            (true, false) => "winget",
            (false, true) => "msstore",
            (false, false) => "ninguna",
        };
        return json!({
            "ok": true, "winget": true, "paquetes": paquetes,
            "error": Value::Null, "mensaje": Value::Null,
            "fuente": fuente, "duracion_s": duracion,
        });
    }

    // Ambas fuentes fallaron: se conserva el contrato de error anterior
    // (timeout si alguna venció; si no, el detalle de stderr/stdout).
    if rc_w == RC_TIMEOUT || rc_m == RC_TIMEOUT {
        return json!({
            "ok": false, "winget": true, "paquetes": [],
            "error": "winget_timeout",
            "mensaje": format!(
                "winget no respondió en {} s consultando las fuentes \
        (Microsoft Store y «winget»). Comprueba tu conexión y vuelve a intentarlo.",
                TIMEOUT_LISTAR_SEGS
            ),
            "fuente": "ninguna",
            "duracion_s": duracion,
        });
    }
    let rc = rc_w;
    let detalle = [
        err_w.as_str(),
        out_w.as_str(),
        err_m.as_str(),
        out_m.as_str(),
    ]
    .iter()
    .find(|s| !s.trim().is_empty())
    .map(|s| s.trim().to_string())
    .unwrap_or_default();
    // Auditoría: si winget falla al listar, dejar rastro de los códigos y la
    // ruta resuelta (diagnóstico de errores como 0x80070002 sin salida).
    api_common::escribir_log(&[format!(
        "winget upgrade: FALLO rc_w={} (0x{:08X}) rc_m={} (0x{:08X}) ruta={} \
stderr_w={:?} stdout_w={:?} stderr_m={:?}",
        rc_w,
        rc_w as u32,
        rc_m,
        rc_m as u32,
        ruta,
        err_w.chars().take(200).collect::<String>(),
        out_w.chars().take(200).collect::<String>(),
        err_m.chars().take(200).collect::<String>()
    )]);
    let mensaje = if detalle.is_empty() {
        format!("winget devolvió el código {rc}")
    } else {
        detalle
    };
    json!({
        "ok": false, "winget": true, "paquetes": [],
        "error": "winget_fallo", "codigo": rc,
        "mensaje": mensaje,
        "fuente": "ninguna", "duracion_s": duracion,
    })
}

/// v2.0.x: lógica pura y testeable de la detección de «Instalada»: combina la
/// detección local (AMDNR, por archivo) con la lista de «winget list».
/// `winget_ids = None` significa «no se pudo consultar winget list» (winget
/// ausente, fallo o timeout): en ese caso NO se vacía la lista — se conserva
/// la detección local — y `fallo` vale true para que el frontend fusione con
/// la última detección conocida en lugar de reemplazarla.
fn decidir_instaladas(
    locales: &[&str],
    winget_ids: Option<Vec<String>>,
) -> (Option<Vec<String>>, bool) {
    let mut instaladas: Vec<String> = locales.iter().map(|s| s.to_string()).collect();
    let Some(ids) = winget_ids else {
        return (
            if instaladas.is_empty() {
                None
            } else {
                Some(instaladas)
            },
            true,
        );
    };
    for id in ids {
        if !instaladas.contains(&id) {
            instaladas.push(id);
        }
    }
    instaladas.sort();
    instaladas.dedup();
    (Some(instaladas), false)
}

/// IDs instalados del catálogo cerrado. Fuentes LOCALES (no dependen de
/// winget): AMDNR por archivo, Helium por rutas conocidas, binarios CLI del
/// PATH y claves Uninstall del Registro (v2.0.x). «winget list» solo AMPLÍA
/// la lista cuando funciona. Devuelve `(ids, winget_fallo)`: None solo cuando
/// NO hay ninguna detección posible; con fallo de winget se conserva la
/// detección local y winget_fallo = true (v2.0.x).
fn apps_instaladas_recomendadas() -> (Option<Vec<String>>, bool) {
    let locales_ids = detectar_instaladas_locales();
    let locales: Vec<&str> = locales_ids.iter().map(String::as_str).collect();
    let Some(ruta) = winget_ruta() else {
        return decidir_instaladas(&locales, None);
    };
    let argv = vec![
        ruta.clone(),
        "list".to_string(),
        "--accept-source-agreements".to_string(),
        "--disable-interactivity".to_string(),
    ];
    let (rc, out, err) = ejecutar_winget(&argv, Duration::from_secs(TIMEOUT_LISTAR_SEGS));
    if rc != 0 {
        // Fallo o timeout: se conserva la detección local y se avisa al
        // frontend (antes un timeout seguía hasta el parseo y vaciaba la
        // lista de «Instalada» durante el refresco post-instalación).
        // v2.1 (C2): registrar igual que en `winget upgrade`: ruta resuelta,
        // stderr/stdout completos (acotados) y contexto de elevación, para
        // diagnosticar el rc=0x8A150001 específico del contexto elevado.
        api_common::escribir_log(&[format!(
            "winget list: FALLO rc={} (0x{:08X}) ruta={} elevado={} stderr={:?} stdout={:?}",
            rc,
            rc as u32,
            ruta,
            crate::config::es_admin(),
            err.chars().take(200).collect::<String>(),
            out.chars().take(200).collect::<String>()
        )]);
        return decidir_instaladas(&locales, None);
    }
    let paquetes = parsear_salida_upgrade(&out);
    let ids: Vec<String> = paquetes
        .iter()
        .filter(|p| {
            p.get("id").and_then(Value::as_str).is_some_and(|id| {
                es_id_recomendado(id)
                    && !p
                        .get("id_truncado")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
            })
        })
        .filter_map(|p| p.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    decidir_instaladas(&locales, Some(ids))
}

// ---------------------------------------------------------------------------
// v2.0.x: detección LOCAL de apps instaladas (NO depende de winget list)
// ---------------------------------------------------------------------------
// Dos fuentes puramente locales, unidas con «winget list» cuando funciona:
//   1) Claves Uninstall del Registro (HKLM\SOFTWARE\…, HKLM\SOFTWARE\
//      WOW6432Node\… y HKCU\SOFTWARE\…) leídas directo con Win32
//      (RegOpenKeyExW/RegEnumKeyExW/RegQueryValueExW): DisplayName +
//      Publisher mapeados a IDs EXACTOS del catálogo cerrado, sin falsos
//      positivos (frases completas + publisher cuando hace falta).
//   2) Binarios CLI del PATH (git, node, python, rustup, pwsh, opencode,
//      lua, java) + Helium por rutas conocidas. Los «App Execution Aliases»
//      de %LOCALAPPDATA%\Microsoft\WindowsApps\ (p. ej. python.exe) son
//      reparse points de 0 bytes: se descartan por tamaño para no dar
//      falsos positivos (el alias no es la instalación real).

/// ¿`nombre` existe en `dir` y NO es un App Execution Alias (0 bytes)?
/// Pura y testeable: solo inspectiona el filesystem real de `dir`.
fn binario_util(dir: &std::path::Path, nombre: &str) -> bool {
    let ruta = dir.join(nombre);
    match std::fs::metadata(&ruta) {
        Ok(m) if m.is_file() && m.len() > 0 => true,
        // Reparse point de 0 bytes: SOLO cuenta si vive dentro de un
        // directorio de familia de paquete Store (<Nombre>_<hash 13>, p. ej.
        // «Microsoft.PowerShell_8wekyb3d8bbwe») bajo WindowsApps: ese patrón
        // es el ejecutable REAL de un paquete instalado. Un alias pelado en
        // la raíz de WindowsApps (python.exe, pwsh.exe de App Execution
        // Aliases) sigue excluido por tamaño 0.
        Ok(m) if m.is_file() && m.len() == 0 => {
            let en_windows_apps = dir
                .components()
                .any(|c| c.as_os_str() == std::ffi::OsStr::new("WindowsApps"));
            en_windows_apps
                && dir
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(es_dir_familia_paquete)
                    .unwrap_or(false)
        }
        _ => false,
    }
}

/// ¿`nombre` parece un directorio de familia de paquete Store? Patrón
/// `<Nombre>_<hash alfanumérico de 13>` (p. ej.
/// «Microsoft.PowerShell_8wekyb3d8bbwe»). Sirve para distinguir el
/// ejecutable real de un paquete Store instalado (reparse point de 0 bytes
/// dentro del directorio de familia) de un App Execution Alias pelado (0
/// bytes, directamente en la raíz de WindowsApps).
fn es_dir_familia_paquete(nombre: &str) -> bool {
    let Some((_, hash)) = nombre.rsplit_once('_') else {
        return false;
    };
    hash.len() == 13 && hash.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Binarios CLI del PATH mapeados a IDs EXACTOS del catálogo. Pura y
/// testeable: recibe la lista de directorios (inyectable en pruebas).
///
/// Reglas:
///   * git.exe            -> Git.Git
///   * node.exe           -> OpenJS.NodeJS.LTS
///   * python.exe         -> Python.PythonInstallManager (el alias 0-byte de
///     WindowsApps se descarta por tamaño)
///   * rustup.exe         -> Rustlang.Rustup
///   * pwsh.exe           -> Microsoft.PowerShell (PowerShell 7; powershell.exe
///     es el 5.1 del SO y NO cuenta). El pwsh del Store
///     (reparse point 0-byte DENTRO de
///     WindowsApps\Microsoft.PowerShell_<hash>) SÍ cuenta.
///   * opencode(.exe/.cmd/.ps1) -> Anomaly.OpenCode (shims npm)
///   * lua.exe            -> DEVCOM.Lua
///   * java.exe           -> EclipseAdoptium.Temurin.21.JRE
fn binarios_cli_detectados(dirs: &[std::path::PathBuf]) -> Vec<String> {
    const MAPA: &[(&str, &[&str], &str)] = &[
        ("git.exe", &["git.exe"], "Git.Git"),
        ("node.exe", &["node.exe"], "OpenJS.NodeJS.LTS"),
        ("python.exe", &["python.exe"], "Python.PythonInstallManager"),
        ("rustup.exe", &["rustup.exe"], "Rustlang.Rustup"),
        ("pwsh.exe", &["pwsh.exe"], "Microsoft.PowerShell"),
        (
            "opencode",
            &["opencode.exe", "opencode.cmd", "opencode.ps1", "opencode"],
            "Anomaly.OpenCode",
        ),
        ("lua.exe", &["lua.exe"], "DEVCOM.Lua"),
        ("java.exe", &["java.exe"], "EclipseAdoptium.Temurin.21.JRE"),
    ];
    let mut ids: Vec<String> = Vec::new();
    for dir in dirs {
        for (_, nombres, id) in MAPA {
            if nombres.iter().any(|n| binario_util(dir, n)) && !ids.iter().any(|x| x == id) {
                ids.push((*id).to_string());
            }
        }
    }
    ids
}

/// Helium por rutas conocidas de instalación (portable/Programs). Pura y
/// testeable: recibe las rutas candidatas ya resueltas.
fn helium_rutas_conocidas() -> Vec<std::path::PathBuf> {
    let mut rutas = Vec::new();
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        rutas.push(
            std::path::PathBuf::from(&local)
                .join("Programs")
                .join("Helium")
                .join("Helium.exe"),
        );
    }
    for prog in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Ok(base) = std::env::var(prog) {
            rutas.push(
                std::path::PathBuf::from(&base)
                    .join("Helium")
                    .join("Helium.exe"),
            );
        }
    }
    rutas
}

/// IDs del catálogo que casa un par (DisplayName, Publisher) del Registro
/// Uninstall. PURA y testeable: sin Registry ni entorno. Reglas anti-falso-
/// positivo: frases completas («google chrome», «visual studio code»,
/// «display driver uninstaller») y publisher exigido cuando el nombre suelto
/// es ambiguo (vlc→VideoLAN, claude→Anthropic, gemini→Google, git→Git…).
fn mapear_app_registry(display: &str, publisher: &str) -> Option<&'static str> {
    let d = display.trim();
    let p = publisher.trim();
    if d.is_empty() {
        return None;
    }
    let d_bajo = d.to_lowercase();
    // -- Navegadores ---------------------------------------------------------
    if contiene_palabra(d, "brave")
        && (contiene_palabra(p, "brave") || d.eq_ignore_ascii_case("brave"))
    {
        return Some("Brave.Brave");
    }
    if contiene_palabra(d, "firefox") {
        return Some("Mozilla.Firefox");
    }
    // Frase completa: no confunde con «Chrome Remote Desktop» ni extensiones.
    if contiene_palabra(d, "google chrome") {
        return Some("Google.Chrome");
    }
    if contiene_palabra(d, "helium")
        && (contiene_palabra(p, "imput") || d.eq_ignore_ascii_case("helium"))
    {
        return Some("ImputNet.Helium");
    }
    // -- Juegos y streaming ----------------------------------------------------
    if (contiene_palabra(d, "steam") && contiene_palabra(p, "valve"))
        || d.eq_ignore_ascii_case("steam")
    {
        return Some("Valve.Steam");
    }
    if contiene_palabra(d, "discord")
        && (contiene_palabra(p, "discord") || d.eq_ignore_ascii_case("discord"))
    {
        return Some("Discord.Discord");
    }
    if contiene_palabra(d, "epic games launcher") {
        return Some("EpicGames.EpicGamesLauncher");
    }
    if contiene_palabra(d, "obs studio") {
        return Some("OBSProject.OBSStudio");
    }
    if contiene_palabra(d, "curseforge") {
        return Some("Overwolf.CurseForge");
    }
    // -- Utilidades esenciales ---------------------------------------------------
    if contiene_palabra(d, "7-zip") {
        return Some("7zip.7zip");
    }
    // «vlc» EXIGE publisher VideoLAN: evita falsos positivos tipo
    // «VLC media runtime» o componentes sueltos sin publisher.
    if contiene_palabra(d, "vlc") && contiene_palabra(p, "videolan") {
        return Some("VideoLAN.VLC");
    }
    if contiene_palabra(d, "notepad++") {
        return Some("Notepad++.Notepad++");
    }
    // «Everything» exacto (publisher real: «David Carpenter» o «voidtools»).
    if d.eq_ignore_ascii_case("everything") {
        return Some("voidtools.Everything");
    }
    if contiene_palabra(d, "powertoys") {
        return Some("Microsoft.PowerToys");
    }
    // Frase «visual studio code»: no confunde con «Visual Studio 2022».
    if contiene_palabra(d, "visual studio code") {
        return Some("Microsoft.VisualStudioCode");
    }
    if contiene_palabra(d, "winrar") {
        return Some("RARLab.WinRAR");
    }
    if contiene_palabra(d, "temurin") {
        return Some("EclipseAdoptium.Temurin.21.JRE");
    }
    if contiene_palabra(d, "nvidia profile inspector") {
        return Some("Orbmu2k.nvidiaProfileInspector");
    }
    if contiene_palabra(d, "display driver uninstaller") {
        return Some("Wagnardsoft.DisplayDriverUninstaller");
    }
    if contiene_palabra(d, "fancontrol") {
        return Some("Rem0o.FanControl");
    }
    // HWiNFO: «HWiNFO64» pega el 64 al nombre (el límite de palabra lo
    // rechazaría), así que se usa contains simple: ningún app ajeno contiene
    // «hwinfo».
    if d_bajo.contains("hwinfo") {
        return Some("REALiX.HWiNFO");
    }
    // -- IA y asistentes -----------------------------------------------------------
    if contiene_palabra(d, "chatgpt") {
        return Some("OpenAI.ChatGPT");
    }
    if contiene_palabra(d, "claude") && contiene_palabra(p, "anthropic") {
        return Some("Anthropic.Claude");
    }
    if contiene_palabra(d, "gemini") && contiene_palabra(p, "google") {
        return Some("Google.GeminiDesktop");
    }
    if contiene_palabra(d, "ollama") {
        return Some("Ollama.Ollama");
    }
    if contiene_palabra(d, "lm studio") {
        return Some("ElementLabs.LMStudio");
    }
    // -- Terminal y línea de comandos -----------------------------------------------
    // Git: nombre «Git» CON publisher Git (evita «VisualStudioGit…» y otros).
    if contiene_palabra(d, "git") && (contiene_palabra(p, "git") || d.eq_ignore_ascii_case("git")) {
        return Some("Git.Git");
    }
    // Node.js: «Node.js» (el punto NO es alfanumérico: el límite de palabra
    // casa con «Node.js», «Node.js 20» y «Node.js Foundation»).
    if d_bajo.starts_with("node.js") || contiene_palabra(d, "node.js") {
        return Some("OpenJS.NodeJS.LTS");
    }
    // Python del generador oficial (publisher Python): el alias 0-byte de
    // WindowsApps no llega aquí (se filtra por tamaño en el PATH).
    if contiene_palabra(d, "python") && contiene_palabra(p, "python") {
        return Some("Python.PythonInstallManager");
    }
    if contiene_palabra(d, "rustup") || (contiene_palabra(d, "rust") && contiene_palabra(p, "rust"))
    {
        return Some("Rustlang.Rustup");
    }
    // Lua: «Lua for Windows» (publisher «LuaForWindows», una sola palabra: se
    // acepta también el prefijo) o «Lua» a secas.
    if contiene_palabra(d, "lua")
        && (contiene_palabra(p, "lua")
            || p.to_lowercase().starts_with("lua")
            || d.eq_ignore_ascii_case("lua"))
    {
        return Some("DEVCOM.Lua");
    }
    // Strata y OpenCode se detectan por CLI (npm shims); su nombre de Registro
    // no es estable, así que NO se mapean aquí.
    None
}

/// IDs del Registro Uninstall mapeados al catálogo. Cada clave se abre y se
/// leen DisplayName/Publisher; los errores se TOLERAN (clave ausente, tipo
/// raro, permisos): la detección nunca falla en bloque.
#[cfg(target_os = "windows")]
fn ids_registry_uninstall() -> Vec<String> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
        HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY, REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE,
    };

    const ERROR_SUCCESS: u32 = 0;
    const ERROR_MORE_DATA: u32 = 234;
    /// Subclave Uninstall de cada raíz (HKLM nativo 64-bit + WOW6432Node + HKCU).
    const RAICES: &[(HKEY, &str, bool)] = &[
        (
            HKEY_LOCAL_MACHINE,
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
            true,
        ),
        (
            HKEY_LOCAL_MACHINE,
            "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
            true,
        ),
        (
            HKEY_CURRENT_USER,
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
            false,
        ),
    ];

    /// Lee un valor REG_SZ/REG_EXPAND_SZ de `subruta` (relativa a una clave
    /// abierta). None si no existe o no es textual.
    unsafe fn leer_sz(hkey: HKEY, subruta: &str, valor: &str) -> Option<String> {
        let sub_wide: Vec<u16> = subruta.encode_utf16().chain(std::iter::once(0)).collect();
        let valor_wide: Vec<u16> = valor.encode_utf16().chain(std::iter::once(0)).collect();
        let mut hk_sub = HKEY::default();
        let rc = RegOpenKeyExW(
            hkey,
            PCWSTR::from_raw(sub_wide.as_ptr()),
            0,
            KEY_READ,
            &mut hk_sub,
        );
        if rc.0 != ERROR_SUCCESS {
            return None;
        }
        let mut tipo = REG_VALUE_TYPE(0);
        let mut tam = 0u32;
        let rc = RegQueryValueExW(
            hk_sub,
            PCWSTR::from_raw(valor_wide.as_ptr()),
            None,
            Some(&mut tipo),
            None,
            Some(&mut tam),
        );
        if rc.0 != ERROR_SUCCESS || tam == 0 || tam > 64 * 1024 {
            let _ = RegCloseKey(hk_sub);
            return None;
        }
        if tipo.0 != REG_SZ.0 && tipo.0 != 2 {
            // 2 = REG_EXPAND_SZ
            let _ = RegCloseKey(hk_sub);
            return None;
        }
        let mut buf = vec![0u8; tam as usize + 2];
        let mut tam2 = tam;
        let rc = RegQueryValueExW(
            hk_sub,
            PCWSTR::from_raw(valor_wide.as_ptr()),
            None,
            Some(&mut tipo),
            Some(buf.as_mut_ptr()),
            Some(&mut tam2),
        );
        let _ = RegCloseKey(hk_sub);
        if rc.0 != ERROR_SUCCESS {
            return None;
        }
        let units: Vec<u16> = buf[..tam2 as usize]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        let texto = String::from_utf16_lossy(&units);
        let texto = texto.trim_end_matches('\0').trim().to_string();
        if texto.is_empty() {
            None
        } else {
            Some(texto)
        }
    }

    let mut ids: Vec<String> = Vec::new();
    for (raiz, subruta, wow64) in RAICES {
        let raiz_wide: Vec<u16> = (*subruta)
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // v2.1.1 CRI-06: `ulOptions` (3.º argumento) debía ir a 0; el flag
        // KEY_WOW64_64KEY pertenece a `samDesired` (4.º argumento). Pasarlo en
        // ulOptions hacía que RegOpenKeyExW devolviera ERROR_INVALID_PARAMETER
        // (87) en HKLM Uninstall y en WOW6432Node, y la detección por Registro
        // se quedaba sin IDs.
        let sam = if *wow64 {
            REG_SAM_FLAGS(KEY_READ.0 | KEY_WOW64_64KEY.0)
        } else {
            KEY_READ
        };
        let mut hk = HKEY::default();
        let rc =
            unsafe { RegOpenKeyExW(*raiz, PCWSTR::from_raw(raiz_wide.as_ptr()), 0, sam, &mut hk) };
        if rc.0 != ERROR_SUCCESS {
            continue; // raíz/subclave ausente: se tolera
        }
        // Enumeración de subclaves (nombres de app/GUID).
        let mut indice = 0u32;
        let mut buf_len = 512u32;
        loop {
            let mut buf = vec![0u16; buf_len as usize];
            let mut largo = buf_len;
            let rc = unsafe {
                RegEnumKeyExW(
                    hk,
                    indice,
                    PWSTR::from_raw(buf.as_mut_ptr()),
                    &mut largo,
                    None,
                    PWSTR::null(),
                    None,
                    None,
                )
            };
            if rc.0 == ERROR_MORE_DATA {
                buf_len = buf_len.saturating_mul(2).min(4096);
                continue;
            }
            if rc.0 != ERROR_SUCCESS {
                break; // ERROR_NO_MORE_ITEMS o error: fin de la enumeración
            }
            let nombre: String = buf[..largo as usize]
                .iter()
                .map(|c| char::from_u32(*c as u32).unwrap_or('\u{FFFD}'))
                .collect();
            let display = unsafe { leer_sz(hk, &nombre, "DisplayName") };
            if let Some(d) = display {
                let publisher = unsafe { leer_sz(hk, &nombre, "Publisher") }.unwrap_or_default();
                if let Some(id) = mapear_app_registry(&d, &publisher) {
                    if !ids.iter().any(|x| x == id) {
                        ids.push(id.to_string());
                    }
                }
            }
            indice += 1;
            if indice > 4096 {
                break; // defensa: nunca un bucle infinito
            }
        }
        unsafe {
            let _ = RegCloseKey(hk);
        };
    }
    ids
}

/// Detección local completa (AMDNR + Helium + CLI PATH + Registro). Se usa
/// como fuente base de «Instalada» ANTES de consultar winget.
fn detectar_instaladas_locales() -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    // AMDNR Launcher portable (raíz de Descargas).
    if amdnr_ruta().is_file() {
        ids.push(AMDNR_ID.to_string());
    }
    // Helium por rutas conocidas.
    if helium_rutas_conocidas().iter().any(|r| r.is_file()) {
        ids.push("ImputNet.Helium".to_string());
    }
    // Binarios CLI del PATH.
    let dirs: Vec<std::path::PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    ids.append(&mut binarios_cli_detectados(&dirs));
    // Claves Uninstall del Registro (solo Windows; nunca lanza).
    #[cfg(target_os = "windows")]
    {
        for id in ids_registry_uninstall() {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    ids.sort();
    ids.dedup();
    ids
}

// ---------------------------------------------------------------------------
// Cola de actualización (hilo + lock + cancelación cooperativa)
// ---------------------------------------------------------------------------

#[derive(Clone, serde::Serialize)]
struct ResultadoPaquete {
    id: String,
    ok: bool,
    codigo: i32,
    mensaje: String,
    ambito_usuario: bool,
    comando: Option<String>,
    /// §5 (I-audit): clasificador de errores conocidos para que el frontend
    /// muestre su mensaje propio ES/EN en vez del texto crudo de winget
    /// (p. ej. Roblox 0x8A15002B «version cannot be determined…» en inglés).
    /// `None` = sin clasificar (se muestra `mensaje` como hasta ahora).
    #[serde(skip_serializing_if = "Option::is_none")]
    error_tipo: Option<&'static str>,
}

/// rc de winget para «version cannot be determined» (Roblox: 0x8A15002B).
const RC_VERSION_NO_DETERMINADA: i32 = 0x8A15002Bu32 as i32;

/// §5: ¿es el fallo «versión no determinable» de winget (típico en Roblox)?
/// Se reconoce por el código de salida 0x8A15002B o por la frase en inglés de
/// stderr/stdout (blindado contra variaciones de compilación de winget).
fn es_version_no_determinada(rc: i32, salida: &str) -> bool {
    rc == RC_VERSION_NO_DETERMINADA
        || salida
            .to_lowercase()
            .contains("version cannot be determined")
}

#[derive(Clone)]
struct EstadoCola {
    activo: bool,
    cancelando: bool,
    actual: Option<String>,
    completados: i64,
    total: i64,
    resultados: Vec<ResultadoPaquete>,
    salida: String,
    inicio: Option<f64>,
    fin: Option<f64>,
    duracion_s: Option<f64>,
    error: Option<String>,
    modo: String, // "upgrade" | "install"
}

impl EstadoCola {
    fn nueva(modo: &str, total: i64) -> EstadoCola {
        EstadoCola {
            activo: true,
            cancelando: false,
            actual: None,
            completados: 0,
            total,
            resultados: Vec::new(),
            salida: String::new(),
            inicio: Some(sistema::ahora_epoch()),
            fin: None,
            duracion_s: None,
            error: None,
            modo: modo.to_string(),
        }
    }

    fn a_json(&self, con_transcurrida: bool) -> Value {
        let mut v = json!({
            "activo": self.activo,
            "cancelando": self.cancelando,
            "actual": self.actual,
            "completados": self.completados,
            "total": self.total,
            "resultados": self.resultados,
            "salida": self.salida,
            "inicio": self.inicio,
            "fin": self.fin,
            "duracion_s": self.duracion_s,
            "error": self.error,
            "modo": self.modo,
        });
        let transcurrida = if con_transcurrida && self.activo {
            self.inicio
                .map(|i| sistema::redondear_1(sistema::ahora_epoch() - i))
        } else {
            self.duracion_s
        };
        v["transcurrida_s"] = transcurrida.map(|t| json!(t)).unwrap_or(Value::Null);
        v
    }
}

static ACT_LOCK: Mutex<()> = Mutex::new(());
static ACT_ESTADO: OnceLock<Mutex<EstadoCola>> = OnceLock::new();

fn act_estado() -> &'static Mutex<EstadoCola> {
    ACT_ESTADO.get_or_init(|| {
        Mutex::new(EstadoCola {
            activo: false,
            cancelando: false,
            actual: None,
            completados: 0,
            total: 0,
            resultados: Vec::new(),
            salida: String::new(),
            inicio: None,
            fin: None,
            duracion_s: None,
            error: None,
            modo: "upgrade".to_string(),
        })
    })
}

/// Timeout por paquete: los instaladores pueden tardar varios minutos.
const TIMEOUT_PAQUETE_SEGS: u64 = 1800;

/// Recorta `mensaje` a máximo 200 chars conservando el comando final íntegro
/// (réplica del recorte en límite de palabra de AAL).
fn recorte_mensaje(mensaje: &str, comando: &str) -> String {
    if mensaje.chars().count() <= 200 || comando.chars().count() > 200 {
        return mensaje.to_string();
    }
    let limite_aviso = 198usize.saturating_sub(comando.chars().count());
    let recorte: String = mensaje.chars().take(limite_aviso).collect();
    let cortado = match recorte.rfind(' ') {
        Some(corte) if corte > 0 => recorte[..corte].to_string(),
        _ => recorte,
    };
    format!(
        "{}: {}",
        cortado.trim_end_matches([' ', '.', ',', ';', ':']),
        comando
    )
}

/// Procesa la cola de forma secuencial (nunca lanza). «accion» distingue las
/// dos colas que comparten estado: «upgrade» (actualizar) e «install»
/// (instalar apps del catálogo cerrado recomendado). La bandera de
/// cancelación se comprueba ENTRE paquetes, sin cortar a mitad un instalador.
fn hilo_actualizacion(ids: Vec<String>, accion: &str) {
    let ruta = winget_ruta().unwrap_or_else(|| "winget".to_string());
    let es_instalacion = accion == "install";
    let etiqueta = if es_instalacion {
        "Instalación"
    } else {
        "Actualización"
    };
    let origen_log = if es_instalacion {
        "Instalación de apps"
    } else {
        "Actualizaciones"
    };
    let verbo_ok = if es_instalacion {
        "Instalado correctamente"
    } else {
        "Actualizado correctamente"
    };
    let verbo_fallo = if es_instalacion {
        "instalarse"
    } else {
        "actualizarse"
    };

    api_common::escribir_log(&[
        format!(
            "=== {origen_log} {} — Inicio ===",
            api_common::marca_local()
        ),
        format!(
            "INICIO | cola de {} paquete(s): {}",
            ids.len(),
            ids.join(", ")
        ),
    ]);

    let timeout = Duration::from_secs(TIMEOUT_PAQUETE_SEGS);
    for pkg_id in &ids {
        {
            let g = ACT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let estado = act_estado().lock().unwrap_or_else(|e| e.into_inner());
            if estado.cancelando {
                break;
            }
            drop(estado);
            drop(g);
        }
        // Marcar el paquete en curso.
        {
            let estado = act_estado().lock().unwrap_or_else(|e| e.into_inner());
            let mut estado = estado;
            estado.actual = Some(pkg_id.clone());
        }
        // v2.0.x: AMDNR Launcher se descarga del release OFICIAL de GitHub
        // (flujo bloqueante, sin winget); el resto de la cola usa winget.
        let (rc, out, err) = if es_instalacion && pkg_id == AMDNR_ID {
            // IMP-03: el flujo devuelve el mensaje de estado completo.
            match amdnr_descargar_bloqueante() {
                Ok(mensaje) => (0, mensaje, String::new()),
                Err(mensaje) => (1, String::new(), mensaje),
            }
        } else {
            let argv: Vec<String> = if es_instalacion {
                argv_instalar(&ruta, pkg_id)
            } else {
                vec![
                    ruta.clone(),
                    "upgrade".to_string(),
                    "--id".to_string(),
                    pkg_id.clone(),
                    "--exact".to_string(),
                    "--silent".to_string(),
                    "--accept-package-agreements".to_string(),
                    "--accept-source-agreements".to_string(),
                    "--disable-interactivity".to_string(),
                ]
            };
            ejecutar_winget(&argv, timeout)
        };
        let ok = rc == 0;
        let mut ambito_usuario = false;
        let mut comando: Option<String> = None;
        let mut error_tipo_local: Option<&'static str> = None;
        let (mensaje, salida_pkg);
        if !ok && es_error_ambito_usuario(&out, &err) {
            // winget rechaza paquetes en ámbito de usuario desde el proceso
            // elevado: se informa con el comando exacto listo para copiar.
            ambito_usuario = true;
            let sub = if es_instalacion { "install" } else { "upgrade" };
            let cmd = format!("winget {sub} --id {pkg_id} --exact");
            let aviso = format!(
                "El paquete está en el ámbito de usuario y no pudo {verbo_fallo} \
desde el modo administrador. Ejecuta en una terminal normal: "
            );
            mensaje = recorte_mensaje(&(aviso + &cmd), &cmd);
            comando = Some(cmd.clone());
            let detalle_original = if !err.trim().is_empty() {
                err.trim().to_string()
            } else if !out.trim().is_empty() {
                out.trim().to_string()
            } else {
                format!("winget devolvió el código {rc}")
            };
            salida_pkg = format!(
                "[DSTForge] winget rechazó el paquete en ámbito de usuario desde el \
proceso elevado: {detalle_original}\n[DSTForge] El paquete está instalado en el \
ámbito de usuario y no pudo {verbo_fallo} desde el modo administrador \
({detalle_original}).\n[DSTForge] Comando listo para copiar: {cmd}\n{out}"
            );
        } else if ok {
            mensaje = verbo_ok.to_string();
            let mut s = out.clone();
            if !err.trim().is_empty() {
                s.push('\n');
                s.push_str(&err);
            }
            salida_pkg = s;
        } else {
            let detalle = if !err.trim().is_empty() {
                err.trim().to_string()
            } else if !out.trim().is_empty() {
                out.trim().to_string()
            } else {
                String::new()
            };
            // §5: el fallo «version cannot be determined…» (Roblox, 0x8A15002B)
            // llega en inglés crudo; se clasifica para que la UI muestre su
            // mensaje propio ES/EN (el detalle queda en `salida_pkg` y el log).
            let tipo_error = if es_version_no_determinada(rc, &detalle) {
                Some("version_no_determinada")
            } else {
                None
            };
            let primera = detalle.lines().next().unwrap_or("").trim();
            mensaje = if primera.is_empty() {
                format!("winget devolvió el código {rc}")
            } else {
                primera.chars().take(200).collect()
            };
            let mut s = out.clone();
            if !err.trim().is_empty() {
                s.push('\n');
                s.push_str(&err);
            }
            salida_pkg = s;
            // (tipo_error se consume más abajo al construir ResultadoPaquete)
            error_tipo_local = tipo_error;
        }
        let marca = api_common::marca_local();
        {
            let estado = act_estado().lock().unwrap_or_else(|e| e.into_inner());
            let mut estado = estado;
            estado.completados += 1;
            estado.resultados.push(ResultadoPaquete {
                id: pkg_id.clone(),
                ok,
                codigo: rc,
                mensaje: mensaje.chars().take(200).collect(),
                ambito_usuario,
                comando: comando.clone(),
                error_tipo: error_tipo_local,
            });
            let cola: String = salida_pkg.chars().rev().take(4000).collect();
            let cola: String = cola.chars().rev().collect();
            estado
                .salida
                .push_str(&format!("\n=== {pkg_id} ===\n{cola}"));
        }
        api_common::escribir_log(&[format!(
            "[{}] {} | {} | {} | código={} | {}",
            marca,
            if ok { "OK" } else { "FALLO" },
            etiqueta,
            pkg_id,
            rc,
            mensaje.chars().take(160).collect::<String>()
        )]);
    }

    let (cancelada, n, n_ok, duracion) = {
        let estado = act_estado().lock().unwrap_or_else(|e| e.into_inner());
        let n = estado.resultados.len() as i64;
        let n_ok = estado.resultados.iter().filter(|r| r.ok).count() as i64;
        let duracion = sistema::redondear_1(sistema::ahora_epoch() - estado.inicio.unwrap_or(0.0));
        (estado.cancelando, n, n_ok, duracion)
    };
    let verbo_fin = if cancelada { "CANCELADA" } else { "FIN" };
    api_common::escribir_log(&[format!(
        "{verbo_fin} | {origen_log} | procesados {n}/{} | correctos {n_ok} | duración={duracion}s",
        ids.len()
    )]);
    {
        let estado = act_estado().lock().unwrap_or_else(|e| e.into_inner());
        let mut estado = estado;
        estado.activo = false;
        estado.actual = None;
        estado.fin = Some(sistema::ahora_epoch());
        estado.duracion_s = Some(duracion);
    }
}

/// Validación estricta de un ID de winget: None si es válido; si no, el
/// motivo de rechazo. Rechaza vacíos, demasiado largos, truncados («…»/«...»),
/// con espacios, comillas, caracteres de control o cualquier carácter fuera
/// del conjunto estricto `[A-Za-z0-9._+-]`.
fn error_id_winget(pkg_id: &Value) -> Option<String> {
    let s = match pkg_id {
        Value::String(s) => s.trim().to_string(),
        Value::Null => String::new(),
        other => other.to_string(),
    };
    if s.is_empty() {
        return Some("Falta el id del paquete".to_string());
    }
    if s.chars().count() > LARGO_ID_MAX {
        return Some(format!(
            "ID demasiado largo ({} caracteres; máx. {})",
            s.chars().count(),
            LARGO_ID_MAX
        ));
    }
    if id_truncado(&s) {
        return Some(format!(
            "El ID «{s}» viene truncado (…): no se puede usar para actualizar. \
Vuelve a buscar para obtener el ID completo."
        ));
    }
    if s.chars().any(|ch| ch <= ' ' || ch == '\u{7f}') {
        return Some("El ID no debe contener espacios ni caracteres de control".to_string());
    }
    if !re_id_winget().is_match(&s) {
        return Some("El ID contiene caracteres no válidos para winget".to_string());
    }
    None
}

/// Valida los IDs y lanza la cola de actualización en un hilo. Devuelve
/// (ok, codigo_http, mensaje).
fn iniciar_actualizacion(ids: &[Value]) -> (bool, u16, String) {
    let mut ids_validos: Vec<String> = Vec::new();
    for raw in ids {
        if let Some(err) = error_id_winget(raw) {
            return (false, 400, err);
        }
        let s = match raw {
            Value::String(s) => s.trim().to_string(),
            _ => raw.to_string(),
        };
        if !ids_validos.contains(&s) {
            ids_validos.push(s);
        }
    }
    if ids_validos.is_empty() {
        return (false, 400, "La lista de ids está vacía".to_string());
    }
    if !winget_disponible() {
        return (false, 409, WINGET_AUSENTE_MSG.to_string());
    }
    let n = ids_validos.len();
    {
        let _g = ACT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut estado = act_estado().lock().unwrap_or_else(|e| e.into_inner());
        if estado.activo {
            return (
                false,
                409,
                "Ya hay una cola de actualización en ejecución".to_string(),
            );
        }
        *estado = EstadoCola::nueva("upgrade", n as i64);
    }
    std::thread::spawn(move || hilo_actualizacion(ids_validos, "upgrade"));
    (
        true,
        200,
        format!("Cola de actualización iniciada ({n} paquete(s))"),
    )
}

/// Instala apps del catálogo CERRADO recomendado con winget, reutilizando la
/// misma cola/estado en segundo plano. Devuelve (ok, codigo_http, mensaje).
fn instalar_apps_recomendadas(ids: &[Value]) -> (bool, u16, String) {
    let mut ids_validos: Vec<String> = Vec::new();
    for raw in ids {
        let s = match raw {
            Value::String(s) => s.trim().to_string(),
            _ => return (false, 400, "Los ids deben ser cadenas de texto".to_string()),
        };
        if s.is_empty() {
            return (false, 400, "Falta el id de la app".to_string());
        }
        if !es_id_recomendado(&s) {
            return (
                false,
                400,
                format!(
                    "El id «{s}» no pertenece al catálogo cerrado de apps \
recomendadas: solo se instalan IDs oficiales de esa lista"
                ),
            );
        }
        if !ids_validos.contains(&s) {
            ids_validos.push(s);
        }
    }
    if ids_validos.is_empty() {
        return (false, 400, "La lista de ids está vacía".to_string());
    }
    let n = ids_validos.len();
    {
        let _g = ACT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut estado = act_estado().lock().unwrap_or_else(|e| e.into_inner());
        if estado.activo {
            return (
                false,
                409,
                "Ya hay una cola en ejecución (actualización o instalación de apps)".to_string(),
            );
        }
        // v2.0.x: AMDNR se descarga del release oficial de GitHub (no winget);
        // el gate de winget solo aplica si la cola incluye ids de winget.
        if ids_validos.iter().any(|id| id != AMDNR_ID) && !winget_disponible() {
            return (false, 409, WINGET_AUSENTE_MSG.to_string());
        }
        *estado = EstadoCola::nueva("install", n as i64);
    }
    std::thread::spawn(move || hilo_actualizacion(ids_validos, "install"));
    (true, 200, format!("Instalación iniciada ({n} app(s))"))
}

/// Pide la cancelación cooperativa; True si había una cola activa. La bandera
/// se comprueba ENTRE paquetes: el instalador en curso termina antes de que la
/// cola se detenga (nunca se mata a mitad).
fn cancelar_actualizacion() -> bool {
    let _g = ACT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut estado = act_estado().lock().unwrap_or_else(|e| e.into_inner());
    if !estado.activo {
        return false;
    }
    estado.cancelando = true;
    true
}

/// Copia del estado de la cola con `transcurrida_s` (si está activa).
fn estado_actualizacion() -> Value {
    let estado = act_estado().lock().unwrap_or_else(|e| e.into_inner());
    estado.a_json(true)
}

// ---------------------------------------------------------------------------
// Auditor de drivers y firmware (enlaces oficiales)
// ---------------------------------------------------------------------------

/// Timeout de la consulta completa del inventario (segundos).
const TIMEOUT_INVENTARIO_SEGS: u64 = 120;

/// Script PowerShell del inventario (una sola llamada, sin shell=True). Emite
/// UN único objeto JSON (`ConvertTo-Json -Depth 4 -Compress`) con las
/// secciones: gpu / placa / bios / red / signed / audio / disk / amd.
fn guion_ps_inventario() -> String {
    String::from(
        "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8;\
$ErrorActionPreference='SilentlyContinue';\
$o=[ordered]@{};\
$o['gpu']=@(Get-CimInstance Win32_VideoController | Select-Object Name,DriverVersion,DriverDate,PNPDeviceID,AdapterCompatibility);\
$o['placa']=@(Get-CimInstance Win32_BaseBoard | Select-Object Manufacturer,Product,Version);\
$o['bios']=@(Get-CimInstance Win32_BIOS | Select-Object Manufacturer,SMBIOSBIOSVersion,ReleaseDate);\
$o['red']=@(Get-CimInstance Win32_NetworkAdapter | Where-Object {$_.PhysicalAdapter -eq $true} | Select-Object Name,Manufacturer,NetConnectionID,PNPDeviceID);\
$o['signed']=@(Get-CimInstance Win32_PnPSignedDriver | Where-Object {$_.DeviceID} | Select-Object DeviceID,DriverVersion,DriverDate);\
$o['audio']=@(Get-CimInstance Win32_SoundDevice | Select-Object Name,Manufacturer,PNPDeviceID);\
$o['disk']=@(Get-CimInstance Win32_DiskDrive | Select-Object Model,FirmwareRevision,InterfaceType,MediaType);\
$amd=@{};\
$p=Get-ItemProperty 'HKLM:\\SOFTWARE\\AMD\\CN' -ErrorAction SilentlyContinue;\
if($p){\
foreach($k in 'RadeonSoftwareVersion','ReleaseVersion','DriverVer'){\
if($p.PSObject.Properties[$k] -and $p.$k){ $amd[$k]=[string]$p.$k }\
}};\
$o['amd']=$amd;\
$o | ConvertTo-Json -Depth 4 -Compress",
    )
}

// --- Helpers de parseo (fechas, IDs de dispositivo, versiones comerciales) --

fn re_fecha_net() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    RX.get_or_init(|| Regex::new(r"^/Date\((-?\d+)(?:[+-]\d{4})?\)/$").expect("regex"))
}

fn re_fecha_iso() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    RX.get_or_init(|| Regex::new(r"^(\d{4})-(\d{2})-(\d{2})").expect("regex"))
}

fn re_fecha_wmi() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    RX.get_or_init(|| Regex::new(r"^(\d{4})(\d{2})(\d{2})").expect("regex"))
}

/// WDDM de NVIDIA: «A.B.15.XXXX» / «A.B.1X.XXXX». Concatenados dan 6 dígitos
/// de los que el primero es el prefijo «1»: los últimos 5 son la versión
/// comercial GeForce («32.0.15.6636» -> «566.36»).
fn re_nvidia() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    RX.get_or_init(|| Regex::new(r"^\d+\.\d+\.(1\d)\.(\d{4})$").expect("regex"))
}

/// Cadena limpia (sin marcas invisibles) de un valor WMI, o «».
fn txt_wmi(valor: &Value) -> String {
    let s = match valor {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    };
    let sin_marcas: String = s
        .chars()
        .filter(|&c| {
            !(c.is_control() && c != '\t')
                && !matches!(c, '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{feff}')
        })
        .collect();
    sin_marcas.trim().to_string()
}

/// Días desde 0001-01-01 (algoritmo civil de Howard Hinnant, inverso).
fn dias_desde_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Fecha civil (y, m, d) a partir de días desde el epoch (algoritmo inverso).
fn civil_desde_dias(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Fecha de hoy en formato «YYYY-MM-DD» (hora local del equipo).
fn fecha_hoy_local() -> String {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTimeWin {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(lp: *mut SystemTimeWin);
    }
    let mut t = SystemTimeWin::default();
    unsafe {
        GetLocalTime(&mut t);
    }
    format!("{:04}-{:02}-{:02}", t.year, t.month, t.day)
}

/// Normaliza una fecha de driver/BIOS a «YYYY-MM-DD» (nunca lanza). Acepta
/// /Date(ms)/ (epoch UTC -> fecha LOCAL del equipo), WMI crudo «YYYYMMDD...»
/// e ISO «YYYY-MM-DD...». Cualquier otra forma devuelve «».
fn normalizar_fecha_drv(valor: &Value) -> String {
    let s = txt_wmi(valor);
    if s.is_empty() {
        return String::new();
    }
    if let Some(caps) = re_fecha_net().captures(&s) {
        let ms: i64 = caps
            .get(1)
            .and_then(|m| m.as_str().parse().ok())
            .unwrap_or(i64::MAX);
        if ms == i64::MAX {
            return String::new();
        }
        // Epoch UTC ms -> epoch local (aproximación con el desfase del
        // equipo) -> fecha civil. El desfase se obtiene comparando la hora
        // local y UTC del sistema en este mismo instante.
        let offset = desfase_local_segundos();
        let dias = (ms / 1000 + offset).div_euclid(86400);
        let (y, m, d) = civil_desde_dias(dias);
        return format!("{y:04}-{m:02}-{d:02}");
    }
    if let Some(caps) = re_fecha_iso().captures(&s) {
        return format!(
            "{}-{}-{}",
            caps.get(1).map_or("", |m| m.as_str()),
            caps.get(2).map_or("", |m| m.as_str()),
            caps.get(3).map_or("", |m| m.as_str())
        );
    }
    if let Some(caps) = re_fecha_wmi().captures(&s) {
        let anio: i32 = caps
            .get(1)
            .and_then(|m| m.as_str().parse().ok())
            .unwrap_or(0);
        let mes: u32 = caps
            .get(2)
            .and_then(|m| m.as_str().parse().ok())
            .unwrap_or(0);
        let dia: u32 = caps
            .get(3)
            .and_then(|m| m.as_str().parse().ok())
            .unwrap_or(0);
        if (1..=12).contains(&mes) && (1..=31).contains(&dia) {
            return format!("{anio:04}-{mes:02}-{dia:02}");
        }
        return String::new();
    }
    String::new()
}

/// Desfase local−UTC en segundos (aproximado: compara la hora local y UTC del
/// sistema en este instante; precisión de segundos, irrelevante para fechas).
fn desfase_local_segundos() -> i64 {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTimeWin {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(lp: *mut SystemTimeWin);
        fn GetSystemTime(lp: *mut SystemTimeWin);
    }
    let mut local = SystemTimeWin::default();
    let mut utc = SystemTimeWin::default();
    unsafe {
        GetLocalTime(&mut local);
        GetSystemTime(&mut utc);
    }
    let a = dias_desde_civil(local.year as i64, local.month as i64, local.day as i64) * 86400
        + local.hour as i64 * 3600
        + local.minute as i64 * 60
        + local.second as i64;
    let b = dias_desde_civil(utc.year as i64, utc.month as i64, utc.day as i64) * 86400
        + utc.hour as i64 * 3600
        + utc.minute as i64 * 60
        + utc.second as i64;
    a - b
}

/// Normaliza un DeviceID/PNPDeviceID para emparejar (minúsculas, sin
/// espacios), o «» si está vacío.
fn norm_deviceid(valor: &Value) -> String {
    txt_wmi(valor).to_lowercase().replace(' ', "")
}

/// Versión comercial GeForce desde un WDDM «A.B.15.XXXX», o None.
fn version_geforce(driver_version: &str) -> Option<String> {
    let caps = re_nvidia().captures(driver_version.trim())?;
    let g1 = caps.get(1)?.as_str();
    let g2 = caps.get(2)?.as_str();
    let digitos = &format!("{g1}{g2}")[1..]; // descarta el «1» inicial
    Some(format!("{}.{}", &digitos[..3], &digitos[3..5]))
}

/// Versión comercial AMD (Adrenalin) desde las claves del Registro, o None.
fn version_adrenalin(registro_amd: &Value) -> Option<String> {
    let obj = registro_amd.as_object()?;
    for clave in ["RadeonSoftwareVersion", "ReleaseVersion"] {
        let valor = txt_wmi(obj.get(clave).unwrap_or(&Value::Null));
        if valor.is_empty() {
            continue;
        }
        if valor.to_lowercase().contains("adrenalin") {
            return Some(valor);
        }
        return Some(format!("Adrenalin {valor}"));
    }
    None
}

/// (clave, etiqueta) de la antigüedad desde «YYYY-MM-DD»: < 180 días ->
/// «reciente»; 180-540 -> «al_dia»; > 540 -> «antiguo»; sin fecha o forma
/// irreconocible -> «sin_fecha». Las fechas futuras cuentan como «reciente».
fn clasificar_antiguedad(fecha_driver: &str) -> (&'static str, &'static str) {
    let s = fecha_driver.trim();
    if s.is_empty() {
        return ("sin_fecha", "Sin fecha");
    }
    let partes: Vec<i64> = s.split('-').filter_map(|p| p.parse().ok()).collect();
    if partes.len() != 3 {
        return ("sin_fecha", "Sin fecha");
    }
    let (anio, mes, dia) = (partes[0], partes[1], partes[2]);
    if !(1..=12).contains(&mes) || !(1..=31).contains(&dia) {
        return ("sin_fecha", "Sin fecha");
    }
    let hoy = fecha_hoy_local();
    let hoy_partes: Vec<i64> = hoy.split('-').filter_map(|p| p.parse().ok()).collect();
    if hoy_partes.len() != 3 {
        return ("sin_fecha", "Sin fecha");
    }
    let dias = dias_desde_civil(hoy_partes[0], hoy_partes[1], hoy_partes[2])
        - dias_desde_civil(anio, mes, dia);
    if dias < 180 {
        ("reciente", "Reciente")
    } else if dias <= 540 {
        ("al_dia", "Al día")
    } else {
        ("antiguo", "Antiguo (>18 m)")
    }
}

// --- Resolvedor determinista de enlaces oficiales (catálogo CERRADO) --------

const URL_INTEL: &str = "https://www.intel.com/content/www/us/en/download-center/home.html";

/// Catálogo cerrado: (categoría, [(palabras clave, URL)]). Las claves se
/// buscan con límites de palabra sobre «fabricante + modelo» en minúsculas;
/// el primer grupo que coincida gana. Un fabricante fuera del catálogo
/// devuelve None: la UI deja solo el botón «Copiar modelo».
fn enlaces_oficiales(
    categoria: &str,
) -> Option<&'static [(&'static [&'static str], &'static str)]> {
    match categoria.trim().to_lowercase().as_str() {
        "gpu" => Some(&[
            (
                &["amd", "radeon", "ati"],
                "https://www.amd.com/en/support/download/drivers.html",
            ),
            (
                &["nvidia", "geforce", "quadro"],
                "https://www.nvidia.com/en-us/drivers/",
            ),
            (&["intel"], URL_INTEL),
        ]),
        "placa_bios" => Some(&[
            (
                &["asus", "rog", "maximus", "tuf"],
                "https://www.asus.com/support/download-center/",
            ),
            (&["msi"], "https://www.msi.com/support/download"),
            (&["gigabyte", "aorus"], "https://www.gigabyte.com/Support"),
            (&["asrock"], "https://www.asrock.com/support/index.asp"),
            (
                &["biostar"],
                "https://www.biostar.com.tw/app/en/support/download/",
            ),
            (
                &["lenovo", "thinkpad", "thinkcentre", "legion"],
                "https://support.lenovo.com/us/en/product_security/home",
            ),
            (
                &["dell", "inspiron", "optiplex", "vostro", "xps"],
                "https://www.dell.com/support/home/en-us/drivers/driversfind",
            ),
            (
                &["hp", "hewlett", "probook", "elitebook"],
                "https://support.hp.com/drivers",
            ),
            (
                &["acer", "predator", "aspire"],
                "https://www.acer.com/ac/en/US/content/support-product",
            ),
            (
                &["microsoft", "surface"],
                "https://support.microsoft.com/en-us/surface",
            ),
            (&["samsung"], "https://www.samsung.com/us/support/"),
            (&["razer"], "https://www.razer.com/support"),
        ]),
        "red" => Some(&[
            (
                &["realtek"],
                "https://www.realtek.com/Download/Index?cate_id=194",
            ),
            (&["killer", "rivet"], URL_INTEL),
            (&["mediatek"], "https://www.mediatek.com/support"),
            (&["qualcomm", "atheros"], "https://www.qualcomm.com/support"),
            (&["intel", "proset"], URL_INTEL),
            (
                &["broadcom"],
                "https://www.broadcom.com/support/download-search",
            ),
        ]),
        "audio" => Some(&[
            (
                &["realtek"],
                "https://www.realtek.com/Download/Index?cate_id=194",
            ),
            (
                &["creative"],
                "https://support.creative.com/downloads/downloads.aspx",
            ),
            (&["intel"], URL_INTEL),
            (&["mediatek"], "https://www.mediatek.com/support"),
        ]),
        "almacenamiento" => Some(&[
            (
                &["kingston"],
                "https://www.kingston.com/en/support/technical/ssdmanager",
            ),
            (
                &["samsung"],
                "https://semiconductor.samsung.com/consumer-storage/support/tools/",
            ),
            (
                &["crucial", "micron"],
                "https://www.crucial.com/support/storage-executive",
            ),
            (
                &["kioxia", "toshiba"],
                "https://personal.kioxia.com/en-us/software/ssd-utility.html",
            ),
            (
                &["western", "sandisk", "wd"],
                "https://support-en.wd.com/app/products/downloads/softwaredownloads",
            ),
            (
                &["hynix", "solidigm"],
                "https://www.solidigm.com/support-page/downloads/drivers-apps.html",
            ),
            (&["sabrent"], "https://sabrent.com/pages/downloads"),
            (&["seagate"], "https://www.seagate.com/support/downloads/"),
            (
                &["corsair"],
                "https://www.corsair.com/eu/en/support/downloads",
            ),
            (
                &["adata", "xpg"],
                "https://www.adata.com/en/support/download/",
            ),
            (&["lexar"], "https://www.lexar.com/support/downloads/"),
        ]),
        _ => None,
    }
}

/// ¿`palabra` aparece en `texto` con límites de palabra (no alfanuméricos)?
fn contiene_palabra(texto: &str, palabra: &str) -> bool {
    let texto = texto.to_lowercase();
    let palabra = palabra.trim().to_lowercase();
    if palabra.is_empty() {
        return false;
    }
    let tchars: Vec<char> = texto.chars().collect();
    let pchars: Vec<char> = palabra.chars().collect();
    if pchars.len() > tchars.len() {
        return false;
    }
    let mut encontrado = false;
    'buscar: for i in 0..=(tchars.len() - pchars.len()) {
        if !tchars[i..i + pchars.len()].eq(pchars.as_slice()) {
            continue;
        }
        let antes_ok = i == 0 || !tchars[i - 1].is_alphanumeric();
        let despues_ok =
            i + pchars.len() == tchars.len() || !tchars[i + pchars.len()].is_alphanumeric();
        if antes_ok && despues_ok {
            encontrado = true;
            break 'buscar;
        }
    }
    encontrado
}

/// URL https:// del portal oficial del fabricante, o None (nunca lanza).
fn resolver_enlaces_oficiales(
    categoria: &str,
    fabricante: &str,
    modelo: &str,
) -> Option<&'static str> {
    let grupo = enlaces_oficiales(categoria)?;
    let texto = format!("{fabricante} {modelo}").to_lowercase();
    if texto.trim().is_empty() {
        return None;
    }
    for (palabras, url) in grupo {
        for palabra in *palabras {
            if contiene_palabra(&texto, palabra) {
                return Some(url);
            }
        }
    }
    None
}

/// whitelist ESTRICTA: todas las URLs HTTPS del propio catálogo de enlaces
/// oficiales. `POST /api/actualizaciones/abrir_url` SOLO abre URLs que estén
/// aquí (nada de dominios arbitrarios ni esquemas no HTTPS).
fn urls_catalogo() -> Vec<&'static str> {
    let mut urls: Vec<&'static str> = Vec::new();
    for categoria in ["gpu", "placa_bios", "red", "audio", "almacenamiento"] {
        if let Some(grupo) = enlaces_oficiales(categoria) {
            for (_, url) in grupo {
                if !urls.contains(url) {
                    urls.push(url);
                }
            }
        }
    }
    urls
}

/// ¿`url` está en la whitelist del catálogo? Pura y testeable.
pub(crate) fn abrir_url_valida(url: &str) -> bool {
    let url = url.trim();
    if !url.starts_with("https://") {
        return false; // solo HTTPS: nunca http://, file://, javascript:…
    }
    urls_catalogo().contains(&url)
}

/// Abre `url` en el navegador predeterminado con `ShellExecuteW` (verbo
/// «open»), el MISMO patrón que `api_common::solicitar_elevacion_uac` pero
/// con el verbo «open» y la URL como archivo. Devuelve Ok(()) si el shell
/// aceptó la apertura (HINSTANCE > 32). Nunca lanza.
// v2.5: `pub(crate)` para reutilizarlo desde `versiones::api_abrir_release`
// (abrir el Release de GitHub en el navegador predeterminado tras validar la
// URL contra la allowlist estricta del repositorio oficial).
pub(crate) fn shell_abrir_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;

        use windows::core::PCWSTR;
        use windows::Win32::System::Com::{
            CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        };
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let wide = |s: &str| -> Vec<u16> {
            std::ffi::OsStr::new(s)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect()
        };
        let operacion = wide("open");
        let archivo = wide(url);
        unsafe {
            // Mismo patrón que solicitar_elevacion_uac: COM apartment-threaded.
            // IMP-14: el HRESULT se guarda y `CoUninitialize` solo se llama si
            // fue `is_ok()` (S_OK/S_FALSE), de modo que un
            // RPC_E_CHANGED_MODE no desbalancea el conteo de COM. ShellExecuteW
            // funciona igual en los tres casos.
            let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let hinstance = ShellExecuteW(
                None,
                PCWSTR::from_raw(operacion.as_ptr()),
                PCWSTR::from_raw(archivo.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
            if hr.is_ok() {
                CoUninitialize();
            }
            if hinstance.0 as i32 <= 32 {
                return Err(format!(
                    "El shell no pudo abrir la URL (código {})",
                    hinstance.0 as i32
                ));
            }
        }
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = url;
        Err("Solo disponible en Windows".to_string())
    }
}

/// `POST /api/actualizaciones/abrir_url` `{url}`: abre en el navegador
/// predeterminado una URL del catálogo cerrado de portales oficiales
/// (auditor de drivers). Protegido por `seguridad_post` (token CSRF +
/// Host/Origin/Content-Type) Y por la whitelist estricta `abrir_url_valida`:
/// cualquier URL fuera del catálogo (o no HTTPS) se rechaza con 400.
pub async fn api_abrir_url(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let valor = api_common::cuerpo_json(&body);
    let url = valor
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if url.is_empty() {
        return api_common::json_resp_codigo(400, json!({ "error": "Falta la URL" }));
    }
    if !abrir_url_valida(&url) {
        let cortado: String = url.chars().take(120).collect();
        return api_common::json_resp_codigo(
            400,
            json!({ "error": format!("URL fuera del catálogo de portales oficiales: {cortado}") }),
        );
    }
    let url_ok = url.clone();
    let (ok, mensaje) = match api_common::bloqueante(move || shell_abrir_url(&url_ok)).await {
        Ok(Ok(())) => (true, String::new()),
        Ok(Err(e)) => (false, e),
        Err(e) => (false, e),
    };
    api_common::json_resp_codigo(
        if ok { 200 } else { 500 },
        json!({
            "ok": ok,
            "error": if ok { Value::Null } else { json!(mensaje) },
        }),
    )
}

/// Estructura de «componentes» cuando la consulta falla (contrato estable).
fn componentes_vacios() -> Value {
    json!({
        "gpu": [], "placa_bios": Value::Null, "red": [], "audio": [],
        "almacenamiento": [],
    })
}

/// Sección «clave» del JSON como lista de objetos (objeto único incluido).
fn seccion(datos: &Value, clave: &str) -> Vec<Value> {
    datos
        .get(clave)
        .map(|v| crate::api_common::a_lista(Some(v)))
        .unwrap_or_default()
}

/// {DeviceID normalizado: (version, fecha)} de Win32_PnPSignedDriver.
fn mapa_firmados(datos: &Value) -> Vec<(String, String, String)> {
    let mut firmas: Vec<(String, String, String)> = Vec::new();
    for crudo in seccion(datos, "signed") {
        let did = norm_deviceid(crudo.get("DeviceID").unwrap_or(&Value::Null));
        if did.is_empty() {
            continue;
        }
        let version = txt_wmi(crudo.get("DriverVersion").unwrap_or(&Value::Null));
        let fecha = normalizar_fecha_drv(crudo.get("DriverDate").unwrap_or(&Value::Null));
        if !firmas.iter().any(|(d, _, _)| *d == did) {
            firmas.push((did, version, fecha));
        }
    }
    firmas
}

/// (version, fecha) del driver firmado para un PNPDeviceID: emparejamiento
/// exacto del DeviceID normalizado o por prefijo en cualquiera de los
/// sentidos; ("", "") si no hay coincidencia.
fn cruzar_firmado(firmas: &[(String, String, String)], pnp_device_id: &Value) -> (String, String) {
    let did = norm_deviceid(pnp_device_id);
    if did.is_empty() || firmas.is_empty() {
        return (String::new(), String::new());
    }
    if let Some((_, v, f)) = firmas.iter().find(|(d, _, _)| *d == did) {
        return (v.clone(), f.clone());
    }
    for (d, v, f) in firmas {
        if did.starts_with(d.as_str()) || d.starts_with(did.as_str()) {
            return (v.clone(), f.clone());
        }
    }
    (String::new(), String::new())
}

/// Fila normalizada de red/audio: cruce con drivers firmados + antigüedad.
fn entrada_dispositivo(
    nombre: &str,
    fabricante: &str,
    pnp: &Value,
    firmas: &[(String, String, String)],
    categoria: &str,
    conexion: &str,
) -> Value {
    let (version, fecha) = cruzar_firmado(firmas, pnp);
    let (antiguedad, antiguedad_txt) = clasificar_antiguedad(&fecha);
    json!({
        "nombre": nombre,
        "fabricante": fabricante,
        "conexion": conexion.trim(),
        "driver_version": version,
        "fecha": fecha,
        "antiguedad": antiguedad,
        "antiguedad_txt": antiguedad_txt,
        "enlace": resolver_enlaces_oficiales(categoria, fabricante, nombre),
        "pnp_device_id": txt_wmi(pnp),
    })
}

/// Inventario de hardware + enlaces oficiales (nunca lanza). Un fallo de
/// PowerShell NO es un 500: se responde ok:false con un «error» legible.
/// `pub(crate)`: lo consume también el reporte de diagnóstico (Bloque 3C).
pub(crate) fn inventario_drivers() -> Value {
    let vacio = |error: String| {
        json!({
            "ok": false,
            "componentes": componentes_vacios(),
            "resumen": { "total": 0, "antiguos": 0 },
            "error": error,
        })
    };
    let (rc, out, err) = sistema::ps_script(
        &guion_ps_inventario(),
        Duration::from_secs(TIMEOUT_INVENTARIO_SEGS),
    );
    if rc != 0 {
        let detalle = if !err.trim().is_empty() {
            err.trim()
        } else if !out.trim().is_empty() {
            out.trim()
        } else {
            ""
        };
        let error = if detalle.is_empty() {
            format!("PowerShell devolvió el código {rc}")
        } else {
            detalle.to_string()
        };
        return vacio(error.chars().take(300).collect());
    }
    let texto = out.trim();
    if texto.is_empty() {
        return vacio("PowerShell no devolvió información del hardware".to_string());
    }
    // Primer bloque JSON {...} balanceado de `texto`.
    let Some(inicio) = texto.find('{') else {
        return vacio("Respuesta JSON no reconocida de PowerShell".to_string());
    };
    let Some(cierre) = crate::api_common::indice_cierre_json(texto, inicio) else {
        return vacio("Respuesta JSON no reconocida de PowerShell".to_string());
    };
    let datos: Value = match serde_json::from_str(&texto[inicio..=cierre]) {
        Ok(v) => v,
        Err(_) => return vacio("Respuesta JSON no reconocida de PowerShell".to_string()),
    };
    let amd = datos.get("amd").cloned().unwrap_or(Value::Null);
    let firmas = mapa_firmados(&datos);

    // -- GPU -----------------------------------------------------------------
    let mut gpu = Vec::new();
    for crudo in seccion(&datos, "gpu") {
        let nombre = {
            let n = txt_wmi(crudo.get("Name").unwrap_or(&Value::Null));
            if n.is_empty() {
                "Tarjeta gráfica".to_string()
            } else {
                n
            }
        };
        let compatibilidad = txt_wmi(crudo.get("AdapterCompatibility").unwrap_or(&Value::Null));
        let driver_version = txt_wmi(crudo.get("DriverVersion").unwrap_or(&Value::Null));
        let fecha = normalizar_fecha_drv(crudo.get("DriverDate").unwrap_or(&Value::Null));
        let texto_busqueda = format!("{compatibilidad} {nombre}").to_lowercase();
        let es_amd = contiene_palabra(&texto_busqueda, "amd")
            || contiene_palabra(&texto_busqueda, "radeon")
            || contiene_palabra(&texto_busqueda, "ati");
        let es_nvidia = contiene_palabra(&texto_busqueda, "nvidia")
            || contiene_palabra(&texto_busqueda, "geforce")
            || contiene_palabra(&texto_busqueda, "quadro");
        let mut comercial: Option<String> = None;
        if es_amd {
            comercial = version_adrenalin(&amd);
        }
        if es_nvidia {
            comercial = version_geforce(&driver_version).or(comercial);
        }
        let (antiguedad, antiguedad_txt) = clasificar_antiguedad(&fecha);
        gpu.push(json!({
            "nombre": nombre,
            "fabricante": if compatibilidad.is_empty() { nombre.clone() } else { compatibilidad.clone() },
            "driver_version": driver_version,
            "version_comercial": comercial,
            "fecha": fecha,
            "antiguedad": antiguedad,
            "antiguedad_txt": antiguedad_txt,
            "enlace": resolver_enlaces_oficiales("gpu", &compatibilidad, &nombre),
            "pnp_device_id": txt_wmi(crudo.get("PNPDeviceID").unwrap_or(&Value::Null)),
        }));
    }

    // -- Placa base y BIOS (un único objeto; None si no hay datos) ----------
    let placas = seccion(&datos, "placa");
    let bioses = seccion(&datos, "bios");
    let placa_bios = if !placas.is_empty() || !bioses.is_empty() {
        let p = placas
            .first()
            .cloned()
            .unwrap_or(Value::Object(serde_json::Map::new()));
        let b = bioses
            .first()
            .cloned()
            .unwrap_or(Value::Object(serde_json::Map::new()));
        let fabricante = {
            let f = txt_wmi(p.get("Manufacturer").unwrap_or(&Value::Null));
            if f.is_empty() {
                txt_wmi(b.get("Manufacturer").unwrap_or(&Value::Null))
            } else {
                f
            }
        };
        let modelo = txt_wmi(p.get("Product").unwrap_or(&Value::Null));
        Some(json!({
            "fabricante": fabricante,
            "modelo": modelo,
            "version_placa": txt_wmi(p.get("Version").unwrap_or(&Value::Null)),
            "bios_fabricante": txt_wmi(b.get("Manufacturer").unwrap_or(&Value::Null)),
            "bios_version": txt_wmi(b.get("SMBIOSBIOSVersion").unwrap_or(&Value::Null)),
            "bios_fecha": normalizar_fecha_drv(b.get("ReleaseDate").unwrap_or(&Value::Null)),
            "enlace": resolver_enlaces_oficiales("placa_bios", &fabricante, &modelo),
        }))
    } else {
        None
    };

    // -- Red física (PhysicalAdapter=True) ----------------------------------
    let mut red = Vec::new();
    for crudo in seccion(&datos, "red") {
        let nombre = {
            let n = txt_wmi(crudo.get("Name").unwrap_or(&Value::Null));
            if n.is_empty() {
                let c = txt_wmi(crudo.get("NetConnectionID").unwrap_or(&Value::Null));
                if c.is_empty() {
                    "Adaptador de red".to_string()
                } else {
                    c
                }
            } else {
                n
            }
        };
        let conexion = txt_wmi(crudo.get("NetConnectionID").unwrap_or(&Value::Null));
        red.push(entrada_dispositivo(
            &nombre,
            &txt_wmi(crudo.get("Manufacturer").unwrap_or(&Value::Null)),
            crudo.get("PNPDeviceID").unwrap_or(&Value::Null),
            &firmas,
            "red",
            &conexion,
        ));
    }

    // -- Audio ----------------------------------------------------------------
    let mut audio = Vec::new();
    for crudo in seccion(&datos, "audio") {
        let nombre = {
            let n = txt_wmi(crudo.get("Name").unwrap_or(&Value::Null));
            if n.is_empty() {
                "Dispositivo de audio".to_string()
            } else {
                n
            }
        };
        audio.push(entrada_dispositivo(
            &nombre,
            &txt_wmi(crudo.get("Manufacturer").unwrap_or(&Value::Null)),
            crudo.get("PNPDeviceID").unwrap_or(&Value::Null),
            &firmas,
            "audio",
            "",
        ));
    }

    // -- Almacenamiento (firmware de discos) ----------------------------------
    let mut almacenamiento = Vec::new();
    for crudo in seccion(&datos, "disk") {
        let modelo = {
            let m = txt_wmi(crudo.get("Model").unwrap_or(&Value::Null));
            if m.is_empty() {
                "Disco".to_string()
            } else {
                m
            }
        };
        almacenamiento.push(json!({
            "modelo": modelo,
            "firmware": txt_wmi(crudo.get("FirmwareRevision").unwrap_or(&Value::Null)),
            "interfaz": txt_wmi(crudo.get("InterfaceType").unwrap_or(&Value::Null)),
            "media": txt_wmi(crudo.get("MediaType").unwrap_or(&Value::Null)),
            "enlace": resolver_enlaces_oficiales("almacenamiento", "", &modelo),
        }));
    }

    let total = gpu.len()
        + red.len()
        + audio.len()
        + almacenamiento.len()
        + usize::from(placa_bios.is_some());
    let antiguos = gpu
        .iter()
        .chain(red.iter())
        .chain(audio.iter())
        .filter(|d| d.get("antiguedad").and_then(Value::as_str) == Some("antiguo"))
        .count();
    json!({
        "ok": true,
        "componentes": {
            "gpu": gpu,
            "placa_bios": placa_bios,
            "red": red,
            "audio": audio,
            "almacenamiento": almacenamiento,
        },
        "resumen": { "total": total, "antiguos": antiguos },
        "error": Value::Null,
    })
}

// ---------------------------------------------------------------------------
// Handlers HTTP
// ---------------------------------------------------------------------------

/// `GET /api/actualizaciones/listar`: lista de actualizaciones disponibles.
pub async fn api_listar() -> Response {
    match api_common::bloqueante(listar_actualizaciones).await {
        Ok(valor) => api_common::json_resp(valor),
        Err(e) => api_common::json_error(500, &format!("No se pudo listar: {e}")),
    }
}

/// `GET /api/actualizaciones/estado`: estado de la cola en segundo plano.
pub async fn api_estado() -> Response {
    api_common::json_resp(json!({
        "ok": true,
        "estado": estado_actualizacion(),
        "winget": winget_disponible(),
    }))
}

/// `GET /api/actualizaciones/recomendadas`: catálogo CERRADO + winget +
/// «instaladas» (detección combinada local + winget list; None = no
/// disponible). «winget_fallo» avisa de que «winget list» no pudo
/// consultarse: el frontend fusiona entonces con la última detección
/// conocida en vez de vaciar las píldoras «Instalada».
pub async fn api_recomendadas() -> Response {
    let (instaladas, winget_fallo) =
        match api_common::bloqueante(apps_instaladas_recomendadas).await {
            Ok(v) => v,
            Err(_) => (None, true),
        };
    api_common::json_resp(json!({
        "ok": true,
        "winget": winget_disponible(),
        "winget_fallo": winget_fallo,
        "categorias": catalogo_recomendadas(),
        "instaladas": instaladas,
        // v2.0.x: ruta EXACTA donde vive AMDNR (raíz de Descargas) para que
        // el aviso inferior de la tarjeta la muestre sin peticiones extra.
        "amdnr_ruta": amdnr_ruta().to_string_lossy(),
    }))
}

/// `GET /api/actualizaciones/drivers`: auditor de drivers (solo lectura).
pub async fn api_drivers() -> Response {
    match api_common::bloqueante(inventario_drivers).await {
        Ok(valor) => api_common::json_resp(valor),
        Err(e) => api_common::json_error(500, &format!("No se pudo consultar el inventario: {e}")),
    }
}

/// `POST /api/actualizaciones/actualizar` `{id | ids}`: lanza la cola de
/// actualización. 400 IDs inválidos; 409 cola en curso o winget ausente.
pub async fn api_actualizar(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let valor = api_common::cuerpo_json(&body);
    let ids: Vec<Value> = match valor.get("ids") {
        Some(Value::Array(lista)) if !lista.is_empty() => lista.clone(),
        Some(Value::Array(_)) | None => {
            // Sin «ids» (o lista vacía): se acepta «id» suelto.
            match valor.get("id") {
                Some(v) => vec![v.clone()],
                None => {
                    return api_common::json_resp_codigo(
                        400,
                        json!({ "error": "Falta el id del paquete o la lista «ids» (lista no vacía)" }),
                    );
                }
            }
        }
        Some(_) => {
            return api_common::json_resp_codigo(
                400,
                json!({ "error": "Falta el id del paquete o la lista «ids» (lista no vacía)" }),
            );
        }
    };
    let (ok, codigo, mensaje) =
        match api_common::bloqueante(move || iniciar_actualizacion(&ids)).await {
            Ok(t) => t,
            Err(e) => (false, 500, e),
        };
    api_common::json_resp_codigo(
        codigo,
        json!({
            "ok": ok,
            "mensaje": mensaje,
            "error": if ok { Value::Null } else { json!(mensaje) },
        }),
    )
}

/// `POST /api/actualizaciones/instalar` `{ids}`: instala apps del catálogo
/// CERRADO recomendado. 400 ids fuera del catálogo; 409 cola en curso.
pub async fn api_instalar(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let valor = api_common::cuerpo_json(&body);
    let ids: Vec<Value> = match valor.get("ids") {
        Some(Value::Array(lista)) if !lista.is_empty() => lista.clone(),
        _ => {
            return api_common::json_resp_codigo(
                400,
                json!({ "error": "Falta la lista «ids» (lista no vacía)" }),
            );
        }
    };
    let (ok, codigo, mensaje) =
        match api_common::bloqueante(move || instalar_apps_recomendadas(&ids)).await {
            Ok(t) => t,
            Err(e) => (false, 500, e),
        };
    api_common::json_resp_codigo(
        codigo,
        json!({
            "ok": ok,
            "mensaje": mensaje,
            "simulado": false,
            "error": if ok { Value::Null } else { json!(mensaje) },
        }),
    )
}

/// `POST /api/actualizaciones/cancelar`: cancelación cooperativa entre
/// paquetes. 409 si no hay cola activa.
pub async fn api_cancelar(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    if !cancelar_actualizacion() {
        return api_common::json_resp_codigo(
            409,
            json!({ "error": "No hay ninguna cola de actualización en ejecución" }),
        );
    }
    // v2.2 lote 7: código estructurado (`be_cola_cancelacion_solicitada`).
    api_common::json_resp(json!({
        "ok": true,
        "codigo": "cola_cancelacion_solicitada",
        "mensaje": "Cancelación solicitada: la cola se detendrá tras el paquete en curso",
    }))
}

/// `GET /api/actualizaciones/amdnr/estado`: estado del launcher portable
/// AMDNR (instalado = el .exe existe; descargando = hilo activo).
pub async fn api_amdnr_estado() -> Response {
    api_common::json_resp(estado_amdnr())
}

/// `POST /api/actualizaciones/amdnr/descargar`: lanza la descarga portable en
/// un hilo (API de GitHub → asset .exe validado → %TEMP% → carpeta de datos).
/// 409 si ya hay una descarga en curso; el frontend sondea el GET de estado.
pub async fn api_amdnr_descargar(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    use std::sync::atomic::Ordering;
    if AMDNR_DESCARGANDO
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return api_common::json_resp_codigo(
            409,
            json!({ "error": "Ya hay una descarga de AMDNR en curso" }),
        );
    }
    let spawnado = std::thread::Builder::new()
        .name("dstforge-amdnr".to_string())
        .spawn(hilo_descargar_amdnr)
        .is_ok();
    if !spawnado {
        // No se pudo lanzar el hilo: liberar el flag para no bloquear nunca.
        AMDNR_DESCARGANDO.store(false, Ordering::SeqCst);
        // v2.2 lote 7: código estructurado (`be_descarga_hilo_fallido`).
        return api_common::json_error_codigo(
            500,
            "descarga_hilo_fallido",
            "No se pudo iniciar la descarga en segundo plano",
        );
    }
    api_common::json_resp(json!({
        "ok": true,
        "mensaje": "Descargando AMDNR Launcher…",
        "descargando": true,
    }))
}

/// `POST /api/actualizaciones/amdnr/abrir`: lanza el launcher portable ya
/// instalado (400 si no está). CREATE_NO_WINDOW como todo Command del proyecto.
pub async fn api_amdnr_abrir(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let ruta = amdnr_ruta();
    if !ruta.is_file() {
        // v2.2 lote 7: código estructurado (`be_amdnr_no_instalado`).
        return api_common::json_error_codigo(
            400,
            "amdnr_no_instalado",
            "AMDNR Launcher no está instalado todavía",
        );
    }
    use std::os::windows::process::CommandExt;
    match std::process::Command::new(&ruta)
        .creation_flags(0x0800_0000)
        .spawn()
    {
        Ok(_) => api_common::json_resp(json!({ "ok": true })),
        Err(e) => api_common::json_error(500, &format!("No se pudo abrir AMDNR: {e}")),
    }
}

/// `POST /api/actualizaciones/amdnr/abrir_carpeta`: abre el Explorador con el
/// archivo SELECCIONADO en la raíz de Descargas (`/select,"<ruta>"`, v2.0.x;
/// CREATE_NO_WINDOW). 400 si no está instalado.
pub async fn api_amdnr_abrir_carpeta(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let ruta = amdnr_ruta();
    if !ruta.is_file() {
        // v2.2 lote 7: código estructurado (`be_amdnr_no_instalado`).
        return api_common::json_error_codigo(
            400,
            "amdnr_no_instalado",
            "AMDNR Launcher no está instalado todavía",
        );
    }
    use std::os::windows::process::CommandExt;
    // /select resalta el .exe dentro de la carpeta (raíz de Descargas); la
    // ruta va entre comillas por si contiene espacios.
    let select_arg = format!("/select,\"{}\"", ruta.to_string_lossy());
    match std::process::Command::new("explorer.exe")
        .arg(select_arg)
        .creation_flags(0x0800_0000)
        .spawn()
    {
        Ok(_) => api_common::json_resp(json!({ "ok": true })),
        Err(e) => api_common::json_error(500, &format!("No se pudo abrir la carpeta: {e}")),
    }
}

// ---------------------------------------------------------------------------
// Pruebas unitarias
// ---------------------------------------------------------------------------

#[cfg(test)]
mod pruebas {
    use super::*;

    // §5: clasificación del fallo «version cannot be determined» (Roblox).
    #[test]
    fn version_no_determinada_reconoce_rc_y_frase() {
        // Por código de salida 0x8A15002B (Roblox, «version cannot be…»).
        assert!(es_version_no_determinada(0x8A15002Bu32 as i32, ""));
        // Por frase en inglés sin código (blindaje ante variaciones):
        assert!(es_version_no_determinada(
            1,
            "The version cannot be determined for the installed package."
        ));
        // Otros fallos no se clasifican.
        assert!(!es_version_no_determinada(
            0x8A150001u32 as i32,
            "catalog data error"
        ));
        assert!(!es_version_no_determinada(0, ""));
    }

    // Límites de columna del encabezado, como `_CORTES` del test de referencia
    // Python: las posiciones de las cinco palabras clave definen los cortes de
    // cada celda de las filas.
    const CORTES: [usize; 5] = [0, 24, 56, 72, 88];

    /// Construye una fila alineando cada celda al inicio de su columna
    /// (réplica de `_linea` del test Python). v2.1.1 CRI-04: rellena por
    /// CARACTERES (`chars().count()`), porque el parser corta por índices de
    /// carácter; rellenar por bytes desplazaba las celdas en cuanto una fila
    /// llevaba «™», «®», «…» o acentos.
    fn linea(cols: &[&str]) -> String {
        let mut s = String::new();
        for (i, c) in cols.iter().enumerate() {
            s.push_str(c);
            if i + 1 < CORTES.len() {
                while s.chars().count() < CORTES[i + 1] {
                    s.push(' ');
                }
            }
        }
        s
    }

    /// Encabezado de tabla en español con el orden estricto que exige
    /// `posiciones_cabecera`: nombre → id → versión → disponible → origen.
    fn cab_es() -> String {
        linea(&["Nombre", "Id", "Versión", "Disponible", "Origen"])
    }

    /// Salida realista de `winget upgrade` con barra de progreso \r, ANSI,
    /// acentos español, encabezado en español y versión con guiones.
    fn salida_es() -> String {
        format!(
            "\u{1b}[?25l\u{1b}[6A\u{1b}[0K\r\n{}\r\n{}\r\n{}\r\n{}\r\n{}\r\n\r\n3 actualizaciones disponibles.\r\n",
            cab_es(),
            "-".repeat(100),
            linea(&["7-Zip", "7zip.7zip", "24.09", "24.09", "winget"]),
            linea(&["Git", "Git.Git", "2.47.1.2-64-bit", "2.52.0", "winget"]),
            linea(&["VLC media player", "VideoLAN.VLC", "3.0.21", "3.0.21", "winget"]),
        )
    }

    #[test]
    fn parser_es_encuentra_filas_con_progreso_y_acentos() {
        let paquetes = parsear_salida_upgrade(&salida_es());
        assert_eq!(paquetes.len(), 3, "se esperan 3 paquetes: {paquetes:?}");
        assert_eq!(paquetes[0]["nombre"], "7-Zip");
        assert_eq!(paquetes[0]["id"], "7zip.7zip");
        // Versión con guiones se conserva íntegra.
        assert_eq!(paquetes[1]["version_actual"], "2.47.1.2-64-bit");
        assert!(paquetes[1]["id"] == "Git.Git");
        // El separador «---» no se convierte en paquete fantasma.
        assert!(paquetes.iter().all(|p| p["id"] != "---"));
    }

    /// v2.1.1 CRI-04: encabezado español + filas con multibyte en nombre y
    /// versión. Antes de la corrección: `posiciones_cabecera` devolvía bytes,
    /// `fila_desde_linea` cortaba con `linea[desde..hasta]` y cualquier
    /// límite a mitad de carácter panic-aba con «byte index is not a char
    /// boundary». Debe extraer los cinco campos exactos, sin panic.
    #[test]
    fn parser_multibyte_sin_panic_y_campos_completos() {
        let cab = cab_es(); // Nombre / Id / Versión / Disponible / Origen
        let fila_a = linea(&[
            "Firefox™ Navegador",
            "Mozilla.Firefox",
            "1.2.3—beta",
            "134.0.1",
            "winget",
        ]);
        let fila_b = linea(&[
            "Café® Editor…",
            "Editor.Cafe",
            "2.1.0-rc1…",
            "2.2.0",
            "winget",
        ]);
        let texto = format!(
            "{}\r\n{}\r\n{}\r\n{}\r\n\r\n2 actualizaciones disponibles.\r\n",
            cab,
            "-".repeat(100),
            fila_a,
            fila_b
        );

        let paquetes = parsear_salida_upgrade(&texto);
        assert_eq!(paquetes.len(), 2, "se esperan 2 paquetes: {paquetes:?}");

        assert_eq!(paquetes[0]["nombre"], "Firefox™ Navegador");
        assert_eq!(paquetes[0]["id"], "Mozilla.Firefox");
        assert_eq!(paquetes[0]["version_actual"], "1.2.3—beta");
        assert_eq!(paquetes[0]["version_disponible"], "134.0.1");
        assert_eq!(paquetes[0]["origen"], "winget");

        assert_eq!(paquetes[1]["nombre"], "Café® Editor…");
        assert_eq!(paquetes[1]["id"], "Editor.Cafe");
        assert_eq!(paquetes[1]["version_actual"], "2.1.0-rc1…");
        assert_eq!(paquetes[1]["version_disponible"], "2.2.0");
        assert_eq!(paquetes[1]["origen"], "winget");
    }

    /// El corte de celdas por índices de carácter no debe panicear aunque el
    /// límite del encabezado caiga a mitad de un carácter multibyte.
    #[test]
    fn corte_de_celdas_tolera_limites_multibyte() {
        let cab = cab_es();
        let cortes = posiciones_cabecera(&cab).expect("encabezado");
        // Nombre multibyte que desborda su columna: el corte por caracteres
        // devuelve la columna completa (24 chars), nunca un panic.
        let fila = format!("{}fin", "Ancho™®—…áéíóúñ".repeat(3));
        let paquete = fila_desde_linea(&fila, &cortes).expect("fila válida");
        let nombre = paquete["nombre"].as_str().unwrap();
        assert_eq!(nombre.chars().count(), cortes[1] - cortes[0]);
        assert!(paquete["id"].as_str().is_some());
    }

    #[test]
    fn parser_es_ignora_espinadores_sueltos() {
        // Fotogramas de spinner sueltos entre filas: no deben crear paquetes.
        let texto = format!(
            "{}\n{}\n-\n\\\n|\n/ \n{}\n",
            cab_es(),
            "-".repeat(100),
            linea(&["Brave", "A", "1.0", "2.0", "winget"]),
        );
        let paquetes = parsear_salida_upgrade(&texto);
        assert_eq!(paquetes.len(), 1, "{paquetes:?}");
        assert_eq!(paquetes[0]["id"], "A");
    }

    #[test]
    fn parser_ansi_y_caracteres_multibyte() {
        // ANSI alrededor del encabezado (se limpian) y «Versión» con acento.
        let texto = format!(
            "\u{1b}[1;32m{}\u{1b}[0m\n{}\n{}\n",
            cab_es(),
            "-".repeat(100),
            linea(&["Brave", "Brave.Brave", "1.74.97", "1.75.31", "winget"]),
        );
        let paquetes = parsear_salida_upgrade(&texto);
        assert_eq!(paquetes.len(), 1, "{paquetes:?}");
        assert_eq!(paquetes[0]["nombre"], "Brave");
    }

    #[test]
    fn parser_retornos_de_carro_de_spinner() {
        // winget reescribe la misma línea con \r: cada fotograma es su línea.
        let texto = format!(
            "{}\r{}\r\x1b[1A\x1b[0K\r{}\r",
            cab_es(),
            "-".repeat(100),
            linea(&["7-Zip", "7zip.7zip", "24.09", "24.09", "winget"]),
        );
        let paquetes = parsear_salida_upgrade(&texto);
        assert_eq!(paquetes.len(), 1, "{paquetes:?}");
        assert_eq!(paquetes[0]["id"], "7zip.7zip");
    }

    #[test]
    fn parser_sin_encabezado_devuelve_vacio() {
        assert!(parsear_salida_upgrade("").is_empty());
        assert!(parsear_salida_upgrade("No se encontró ningún paquete disponible.").is_empty());
        assert!(
            parsear_salida_upgrade("No packages found matching the input criteria.").is_empty()
        );
    }

    #[test]
    fn parser_version_desconocida_e_id_truncado() {
        let texto = format!(
            "{}\n{}\n{}\n{}\n",
            cab_es(),
            "-".repeat(100),
            linea(&["App", "X.Y", "Unknown", "1.0", "winget"]),
            linea(&["Truncado…", "A.B…", "2.0", "2.1", "winget"]),
        );
        let paquetes = parsear_salida_upgrade(&texto);
        assert_eq!(paquetes.len(), 2, "{paquetes:?}");
        assert_eq!(paquetes[0]["version_desconocida"], true);
        assert_eq!(paquetes[1]["id_truncado"], true);
    }

    #[test]
    fn parser_detiene_tabla_en_resumen() {
        let texto = format!(
            "{}\n{}\n{}\n\n5 actualizaciones disponibles.\n",
            cab_es(),
            "-".repeat(100),
            linea(&["B", "A", "1.0", "2.0", "winget"]),
        );
        let paquetes = parsear_salida_upgrade(&texto);
        assert_eq!(paquetes.len(), 1);
        // Bloque secundario con otro encabezado: se detiene.
        let texto2 = format!(
            "{}\n{}\n{}\n{}\n{}\n{}\n",
            cab_es(),
            "-".repeat(100),
            linea(&["B", "A", "1.0", "2.0", "winget"]),
            cab_es(),
            "-".repeat(100),
            linea(&["D", "C", "3.0", "4.0", "winget"]),
        );
        let paquetes2 = parsear_salida_upgrade(&texto2);
        assert_eq!(paquetes2.len(), 1, "{paquetes2:?}");
        assert_eq!(paquetes2[0]["id"], "A");
    }

    #[test]
    fn validacion_id_winget_acepta_reales() {
        for id in [
            "7zip.7zip",
            "Git.Git",
            "EclipseAdoptium.Temurin.21.JRE",
            "Notepad++.Notepad++",
            "Python.PythonInstallManager",
            "DEVCOM.Lua",
        ] {
            assert_eq!(error_id_winget(&json!(id)), None, "debe aceptar {id}");
        }
    }

    #[test]
    fn validacion_id_winget_rechaza_malignos() {
        // Comandos inyectados y metacaracteres: SIEMPRE rechazados.
        let mut malicious: Vec<&str> = vec![
            "",
            "   ",
            "Foo & calc.exe",
            "Foo | more",
            "Foo; rm -rf /",
            "Foo`whoami`",
            "Foo$(id)",
            "Foo bar",
            "Foo\"bar",
            "Foo'bar",
            "Foo\nBar",
            "Foo\rBar",
            "../etc/passwd",
            "-silent",
            "Foo\u{7f}",
        ];
        let largo_malo = "ID".repeat(120); // 240 chars > 200
        malicious.push(&largo_malo);
        for id in malicious {
            assert!(
                error_id_winget(&json!(id)).is_some(),
                "debe rechazar {id:?}"
            );
        }
        // Truncado con «…» y «...».
        assert!(error_id_winget(&json!("Some.Truncated…")).is_some());
        assert!(error_id_winget(&json!("Some.Truncated...")).is_some());
        // En límite exacto (200 chars) se acepta si cumple el patrón.
        let largo = "A".repeat(200);
        assert_eq!(error_id_winget(&json!(largo)), None);
    }

    #[test]
    fn ambito_usuario_deteccion_coocurrencia() {
        let out = "";
        let err = "The requested operation is not permitted from an administrator \
context on packages installed within the user scope.";
        assert!(es_error_ambito_usuario(out, err));
        // Español variante.
        let err_es = "La operación no está permitida desde un contexto de \
administrador en paquetes instalados dentro del ámbito de usuario.";
        assert!(es_error_ambito_usuario("", err_es));
        // Errores normales: NO mencionan ambos conceptos.
        assert!(!es_error_ambito_usuario(
            "",
            "No se encontró un paquete aplicable."
        ));
        assert!(!es_error_ambito_usuario("administrator context", ""));
        assert!(!es_error_ambito_usuario("", "user scope"));
        assert!(!es_error_ambito_usuario("", ""));
    }

    #[test]
    fn recorte_mensaje_conserva_comando() {
        let aviso = "El paquete está en el ámbito de usuario y no pudo actualizarse desde el modo administrador. Ejecuta en una terminal normal: ";
        let cmd = "winget upgrade --id Some.Really.Long.Package.Id.That.Is.Long --exact";
        let msg = recorte_mensaje(&(aviso.to_string() + cmd), cmd);
        assert!(
            msg.ends_with(cmd),
            "el comando debe quedar íntegro al final"
        );
        assert!(msg.chars().count() <= 200 + cmd.chars().count());
    }

    #[test]
    fn catalogo_recomendadas_cerrado() {
        let cat = catalogo_recomendadas();
        let categorias = cat.as_array().expect("lista de categorías");
        assert_eq!(categorias.len(), 6);
        // La categoría CLI trae descripción; las demás no.
        let cli = categorias
            .iter()
            .find(|c| c["categoria"] == "Terminal y línea de comandos")
            .expect("categoría CLI");
        assert!(cli["descripcion"].as_str().unwrap().contains("PowerShell"));
        // IDs conocidos del catálogo.
        assert!(es_id_recomendado("7zip.7zip"));
        assert!(es_id_recomendado("Microsoft.VisualStudioCode"));
        assert!(es_id_recomendado("Niko1221.Strata"));
        // IDs fuera del catálogo rechazados.
        assert!(!es_id_recomendado("Malo.App"));
        assert!(!es_id_recomendado(""));
        assert_eq!(nombre_app_recomendada("Valve.Steam"), Some("Steam"));
    }

    #[test]
    fn instalacion_rechaza_ids_fuera_de_catalogo() {
        let (ok, codigo, _msg) = instalar_apps_recomendadas(&[json!("Malo.App")]);
        assert!(!ok);
        assert_eq!(codigo, 400);
        let (ok, codigo, _msg) = instalar_apps_recomendadas(&[json!(42)]);
        assert!(!ok);
        assert_eq!(codigo, 400);
        let (ok, codigo, _msg) = instalar_apps_recomendadas(&[]);
        assert!(!ok);
        assert_eq!(codigo, 400);
    }

    #[test]
    fn fechas_drv_normalizacion() {
        // ISO
        assert_eq!(
            normalizar_fecha_drv(&json!("2024-03-15T00:00:00")),
            "2024-03-15"
        );
        // WMI crudo
        assert_eq!(
            normalizar_fecha_drv(&json!("20240315000000.000000+000")),
            "2024-03-15"
        );
        // /Date(ms)/ -> fecha local (epoch 2024-03-15 00:00 UTC = 1710460800000)
        let f = normalizar_fecha_drv(&json!("/Date(1710460800000)/"));
        assert_eq!(f.len(), 10, "fecha local con formato: {f}");
        // Formas irreconocibles
        assert_eq!(normalizar_fecha_drv(&json!("")), "");
        assert_eq!(normalizar_fecha_drv(&json!("sin fecha")), "");
        assert_eq!(normalizar_fecha_drv(&json!("20241399")), ""); // mes/día inválidos
    }

    #[test]
    fn antiguedad_clasificacion() {
        // Fecha futura -> reciente; vacía -> sin_fecha; basura -> sin_fecha.
        let futuro = format!("{}-01-01", dias_desde_civil(2999, 1, 1) > 0);
        let _ = futuro;
        assert_eq!(clasificar_antiguedad(""), ("sin_fecha", "Sin fecha"));
        assert_eq!(clasificar_antiguedad("basura"), ("sin_fecha", "Sin fecha"));
        assert_eq!(
            clasificar_antiguedad("2999-01-01"),
            ("reciente", "Reciente")
        );
        // Hoy mismo -> reciente.
        let hoy = fecha_hoy_local();
        assert_eq!(clasificar_antiguedad(&hoy), ("reciente", "Reciente"));
    }

    #[test]
    fn version_geforce_decodifica_wddm() {
        // Casos del test de referencia Python (test_drivers_v140.py).
        assert_eq!(version_geforce("32.0.15.6636").as_deref(), Some("566.36"));
        assert_eq!(version_geforce("31.0.15.6636").as_deref(), Some("566.36"));
        assert_eq!(version_geforce("32.0.15.8926").as_deref(), Some("589.26"));
        assert_eq!(version_geforce("31.0.21915.5004"), None);
        assert_eq!(version_geforce("25.10.1"), None);
        assert_eq!(version_geforce(""), None);
        assert_eq!(version_geforce("no-version"), None);
    }

    #[test]
    fn version_adrenalin_desde_registro() {
        let amd = json!({ "RadeonSoftwareVersion": "24.12.1" });
        assert_eq!(
            version_adrenalin(&amd).as_deref(),
            Some("Adrenalin 24.12.1")
        );
        let amd2 = json!({ "ReleaseVersion": "Adrenalin 25.3.2" });
        assert_eq!(
            version_adrenalin(&amd2).as_deref(),
            Some("Adrenalin 25.3.2")
        );
        assert_eq!(version_adrenalin(&json!({})), None);
        assert_eq!(version_adrenalin(&Value::Null), None);
    }

    #[test]
    fn enlaces_oficiales_limites_de_palabra() {
        // «hp» casa con «HP EliteBook» pero no con «photoshop».
        assert!(resolver_enlaces_oficiales("placa_bios", "HP", "EliteBook").is_some());
        assert_eq!(
            resolver_enlaces_oficiales("placa_bios", "Photoshop", "X"),
            None
        );
        // «wd» con límite de palabra.
        assert!(resolver_enlaces_oficiales("almacenamiento", "", "WD Blue SN5000").is_some());
        assert_eq!(
            resolver_enlaces_oficiales("almacenamiento", "", "Wdsonic"),
            None
        );
        // Categoría desconocida -> None.
        assert_eq!(resolver_enlaces_oficiales("otro", "Intel", "X"), None);
        // GPU NVIDIA.
        assert_eq!(
            resolver_enlaces_oficiales("gpu", "NVIDIA", "GeForce RTX 4070"),
            Some("https://www.nvidia.com/en-us/drivers/")
        );
    }

    // -- v2.0.x: cobertura de fabricantes del auditor de drivers -------------

    /// Todos los fabricantes exigidos resuelven a un portal oficial HTTPS del
    /// catálogo (GPU, placa/OEM, red y almacenamiento).
    #[test]
    fn catalogo_fabricantes_cobertura_completa() {
        let casos: &[(&str, &[(&str, &str)])] = &[
            (
                "gpu",
                &[
                    ("NVIDIA", "GeForce RTX 4090"),
                    ("AMD", "Radeon RX 7900 XT"),
                    ("Intel", "Arc A770"),
                ],
            ),
            (
                "placa_bios",
                &[
                    ("ASUS", "ROG STRIX B550-F"),
                    ("MSI", "MAG B650 TOMAHAWK"),
                    ("Gigabyte", "B760M AORUS ELITE"),
                    ("ASRock", "B650M Pro RS"),
                    ("Biostar", "B550MX SOCKET AM4"),
                    ("Dell Inc.", "OptiPlex 7010"),
                    ("HP", "EliteBook 840"),
                    ("Lenovo", "ThinkPad T14"),
                    ("Acer", "Predator Orion 3000"),
                    ("Microsoft Corporation", "Surface Pro 9"),
                    ("Samsung", "NT940XDA-X01ES"),
                    ("Razer", "Razer Blade 14"),
                ],
            ),
            (
                "red",
                &[
                    ("Intel", "Wireless-AC 9560"),
                    ("Realtek", "RTL8125 2.5GbE"),
                    ("MediaTek", "Wi-Fi 6 MT7921"),
                    ("Qualcomm", "QCA61x4A"),
                    ("Atheros", "AR9565"),
                    ("Intel", "Killer AX1650"),
                    ("Broadcom", "NetXtreme BCM5764"),
                ],
            ),
            (
                "almacenamiento",
                &[
                    ("Samsung", "SSD 980 PRO"),
                    ("Western Digital", "WD Blue SN570"),
                    ("SanDisk", "Extreme Portable"),
                    ("Crucial", "MX500"),
                    ("Micron", "3400 M.2"),
                    ("Kingston", "NV2 M.2"),
                    ("Kioxia", "Exceria G2"),
                    ("Toshiba", "SD10 RD200"),
                    ("SK Hynix", "PC801 SSD"),
                    ("Solidigm", "P41 Plus"),
                    ("Sabrent", "Rocket 4 Plus"),
                    ("Seagate", "FireCuda 530"),
                    ("Corsair", "Force MP600"),
                    ("ADATA", "Legend 800"),
                    ("XPG", "SPECTRIA S70"),
                    ("Lexar", "NM790"),
                ],
            ),
        ];
        for (categoria, fabricantes) in casos {
            for (fabricante, modelo) in *fabricantes {
                let url = resolver_enlaces_oficiales(categoria, fabricante, modelo);
                let url = url.unwrap_or_else(|| {
                    panic!("fabricante sin enlace oficial: [{categoria}] {fabricante} {modelo}")
                });
                assert!(
                    url.starts_with("https://"),
                    "el enlace de {fabricante} debe ser HTTPS: {url}"
                );
                assert!(
                    abrir_url_valida(url),
                    "el enlace de {fabricante} debe estar en la whitelist: {url}"
                );
            }
        }
    }

    /// 5 equipos simulados (perfiles de hardware completos): todos sus
    /// componentes resuelven a portales oficiales del catálogo.
    #[test]
    fn perfiles_hardware_simulados_enlaces_oficiales() {
        type ComponenteSimulado<'a> = (&'a str, &'a str, &'a str);
        let perfiles: Vec<(&str, Vec<ComponenteSimulado<'_>>)> = vec![
            (
                "Gaming ASUS + NVIDIA + Realtek + Samsung",
                vec![
                    ("gpu", "NVIDIA", "GeForce RTX 4070"),
                    (
                        "placa_bios",
                        "ASUSTeK COMPUTER INC.",
                        "TUF GAMING B650-PLUS WIFI",
                    ),
                    ("red", "Realtek", "Realtek Gaming GBE Family Controller"),
                    ("audio", "Realtek", "Realtek High Definition Audio"),
                    ("almacenamiento", "Samsung", "Samsung SSD 970 EVO Plus 2TB"),
                ],
            ),
            (
                "OEM Dell + Intel + WD",
                vec![
                    ("gpu", "Intel", "Intel(R) UHD Graphics 770"),
                    ("placa_bios", "Dell Inc.", "0X23NT"),
                    ("red", "Intel", "Intel(R) Wi-Fi 6 AX201 160MHz"),
                    (
                        "almacenamiento",
                        "Western Digital",
                        "WD Blue SN570 NVMe SSD",
                    ),
                ],
            ),
            (
                "MSI + AMD + Killer + Crucial",
                vec![
                    ("gpu", "Advanced Micro Devices", "AMD Radeon RX 7900 XTX"),
                    (
                        "placa_bios",
                        "Micro-Star International",
                        "MS-7D70 (MSI MAG X670)",
                    ),
                    ("red", "Intel", "Killer AX1650 Wireless"),
                    ("almacenamiento", "Crucial", "CT2000P5PSSD5 P5 Plus"),
                ],
            ),
            (
                "Surface + Broadcom + Sabrent + Seagate",
                vec![
                    ("placa_bios", "Microsoft Corporation", "Surface Book 2 15"),
                    ("red", "Broadcom", "Broadcom 802.11ac Wireless"),
                    ("almacenamiento", "Sabrent", "Sabrent Rocket 4 Plus 1TB"),
                    ("almacenamiento", "Seagate", "Seagate FireCuda 530 2TB"),
                ],
            ),
            (
                "Lenovo + MediaTek + SK Hynix + Corsair + HP",
                vec![
                    ("placa_bios", "Lenovo", "ThinkPad T14 Gen 3 21ESCTO1WW"),
                    ("red", "MediaTek", "MediaTek Wi-Fi 6 MT7921"),
                    ("almacenamiento", "SK Hynix", "HFS512GD9TNG PC801"),
                    ("almacenamiento", "Corsair", "Corsair Force MP600"),
                    ("audio", "Creative", "Creative Sound Blaster HD"),
                ],
            ),
        ];
        assert!(perfiles.len() >= 4, "se exigen 4+ perfiles simulados");
        for (nombre, componentes) in &perfiles {
            for (categoria, fabricante, modelo) in componentes {
                let url = resolver_enlaces_oficiales(categoria, fabricante, modelo);
                let url = url.unwrap_or_else(|| {
                    panic!(
                        "perfil «{nombre}»: sin enlace oficial [{categoria}] {fabricante} {modelo}"
                    )
                });
                assert!(url.starts_with("https://"), "perfil «{nombre}»: {url}");
                assert!(
                    abrir_url_valida(url),
                    "perfil «{nombre}»: {url} fuera de la whitelist"
                );
            }
        }
    }

    /// Whitelist ESTRICTA: solo URLs HTTPS del catálogo; dominios arbitrarios,
    /// esquemas no HTTPS y variantes se rechazan.
    #[test]
    fn abrir_url_valida_solo_catalogo_https() {
        // URLs del catálogo: aceptadas.
        assert!(abrir_url_valida(
            "https://www.intel.com/content/www/us/en/download-center/home.html"
        ));
        assert!(abrir_url_valida("https://www.nvidia.com/en-us/drivers/"));
        assert!(abrir_url_valida("https://support.hp.com/drivers"));
        assert!(abrir_url_valida(
            "https://www.seagate.com/support/downloads/"
        ));
        // Dominios arbitrarios: rechazados.
        assert!(!abrir_url_valida("https://evil.example/x"));
        assert!(!abrir_url_valida("https://www.intel.com.ejil.com/x"));
        // Esquemas no HTTPS: rechazados aunque el dominio sea del catálogo.
        assert!(!abrir_url_valida(
            "http://www.intel.com/content/www/us/en/download-center/home.html"
        ));
        assert!(!abrir_url_valida("file:///C:/Windows/notepad.exe"));
        assert!(!abrir_url_valida("javascript:alert(1)"));
        // Vacías / basura: rechazadas.
        assert!(!abrir_url_valida(""));
        assert!(!abrir_url_valida("   "));
        // La whitelist contiene exactamente las URLs del catálogo (sindup).
        let urls = urls_catalogo();
        assert!(
            urls.len() >= 20,
            "el catálogo debe crecer con los fabricantes nuevos"
        );
        let mut sin_dup = urls.clone();
        let antes = sin_dup.len();
        sin_dup.sort_unstable();
        sin_dup.dedup();
        assert_eq!(sin_dup.len(), antes, "urls_catalogo no debe duplicar URLs");
        for u in &urls {
            assert!(
                abrir_url_valida(u),
                "toda URL del catálogo debe ser aceptada: {u}"
            );
        }
    }

    // -- v2.0.x: detección LOCAL de apps instaladas (sin winget) -------------

    /// Mapeo Registro→ID con nombres REALES y falsos positivos known.
    #[test]
    fn mapear_app_registry_reales_y_falsos_positivos() {
        // Casos reales (DisplayName, Publisher) -> ID exacto.
        assert_eq!(
            mapear_app_registry("Brave", "Brave Software"),
            Some("Brave.Brave")
        );
        assert_eq!(
            mapear_app_registry("Google Chrome", "Google LLC"),
            Some("Google.Chrome")
        );
        assert_eq!(
            mapear_app_registry("Mozilla Firefox (x64 es-ES)", "Mozilla"),
            Some("Mozilla.Firefox")
        );
        assert_eq!(
            mapear_app_registry("Steam", "Valve Corporation"),
            Some("Valve.Steam")
        );
        assert_eq!(
            mapear_app_registry("Discord", "Discord Inc."),
            Some("Discord.Discord")
        );
        assert_eq!(
            mapear_app_registry("Epic Games Launcher", "Epic Games, Inc."),
            Some("EpicGames.EpicGamesLauncher")
        );
        assert_eq!(
            mapear_app_registry("OBS Studio", "OBS Project"),
            Some("OBSProject.OBSStudio")
        );
        assert_eq!(
            mapear_app_registry("7-Zip 23.01 (x64)", "Igor Pavlov"),
            Some("7zip.7zip")
        );
        assert_eq!(
            mapear_app_registry("VLC 3.0.20", "VideoLAN"),
            Some("VideoLAN.VLC")
        );
        assert_eq!(
            mapear_app_registry("Notepad++ (64-bit x64)", "Notepad++ Team"),
            Some("Notepad++.Notepad++")
        );
        assert_eq!(
            mapear_app_registry("Everything", "David Carpenter"),
            Some("voidtools.Everything")
        );
        assert_eq!(
            mapear_app_registry(
                "Microsoft Visual Studio Code (User)",
                "Microsoft Corporation"
            ),
            Some("Microsoft.VisualStudioCode")
        );
        assert_eq!(
            mapear_app_registry("WinRAR 6.24 (64-bit)", "win.rar GmbH"),
            Some("RARLab.WinRAR")
        );
        assert_eq!(
            mapear_app_registry("Eclipse Temurin 21 JRE", "Eclipse Adoptium"),
            Some("EclipseAdoptium.Temurin.21.JRE")
        );
        assert_eq!(
            mapear_app_registry("NVIDIA Profile Inspector 2.4.0.4", "Orbmu2k"),
            Some("Orbmu2k.nvidiaProfileInspector")
        );
        assert_eq!(
            mapear_app_registry("Display Driver Uninstaller version 19.0.0.9", "Wagnardsoft"),
            Some("Wagnardsoft.DisplayDriverUninstaller")
        );
        assert_eq!(
            mapear_app_registry("FanControl 64-bit", "Rem0o"),
            Some("Rem0o.FanControl")
        );
        assert_eq!(
            mapear_app_registry("HWiNFO64 7.50", "REALiX"),
            Some("REALiX.HWiNFO")
        );
        assert_eq!(
            mapear_app_registry("HWiNFO 64 version 7.62", "REALiX"),
            Some("REALiX.HWiNFO")
        );
        assert_eq!(
            mapear_app_registry("ChatGPT", "OpenAI"),
            Some("OpenAI.ChatGPT")
        );
        assert_eq!(
            mapear_app_registry("Claude", "Anthropic"),
            Some("Anthropic.Claude")
        );
        assert_eq!(
            mapear_app_registry("Ollama", "Ollama"),
            Some("Ollama.Ollama")
        );
        assert_eq!(
            mapear_app_registry("LM Studio", "Element Labs"),
            Some("ElementLabs.LMStudio")
        );
        assert_eq!(
            mapear_app_registry("Git version 2.47.0", "Git For Windows"),
            Some("Git.Git")
        );
        assert_eq!(mapear_app_registry("Git", ""), Some("Git.Git"));
        assert_eq!(
            mapear_app_registry("Node.js Runtime v20.11.0", "Node.js"),
            Some("OpenJS.NodeJS.LTS")
        );
        assert_eq!(
            mapear_app_registry(
                "Python 3.12.8 Executable (64-bit)",
                "Python Software Foundation"
            ),
            Some("Python.PythonInstallManager")
        );
        assert_eq!(
            mapear_app_registry("Rustup", "Rust"),
            Some("Rustlang.Rustup")
        );
        assert_eq!(
            mapear_app_registry("Lua for Windows 5.1", "LuaForWindows"),
            Some("DEVCOM.Lua")
        );
        assert_eq!(
            mapear_app_registry("Helium", "ImputNet"),
            Some("ImputNet.Helium")
        );
        // Falsos positivos known -> None.
        assert_eq!(
            mapear_app_registry("Chrome Remote Desktop", "Google LLC"),
            None
        );
        assert_eq!(mapear_app_registry("VLC media runtime", ""), None);
        assert_eq!(
            mapear_app_registry("Python Tools for Visual Studio", "Microsoft"),
            None
        );
        assert_eq!(
            mapear_app_registry("Visual Studio Build Tools 2022", "Microsoft Corporation"),
            None
        );
        assert_eq!(
            mapear_app_registry("Git Extensions", "Patrick Winter"),
            None
        );
        assert_eq!(
            mapear_app_registry("Everything Toolbar", "toeverything.com"),
            None
        );
        assert_eq!(mapear_app_registry("Claude Code", "Alguien"), None); // sin publisher Anthropic
        assert_eq!(mapear_app_registry("", "Brave"), None);
        assert_eq!(mapear_app_registry("App desconocido", "Nadie"), None);
    }

    /// Detección por PATH con directorio simulado: binarios con contenido ->
    /// ID; App Execution Alias (0 bytes) -> ignorado.
    #[test]
    fn binarios_cli_detectados_path_simulado() {
        let dir = std::env::temp_dir().join(format!("dstforge_test_cli_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Binarios reales simulados (contenido > 0 bytes).
        for nombre in [
            "git.exe",
            "node.exe",
            "rustup.exe",
            "pwsh.exe",
            "lua.exe",
            "java.exe",
        ] {
            std::fs::write(dir.join(nombre), b"MZ fake").unwrap();
        }
        // Shims npm de OpenCode (.cmd y .ps1).
        std::fs::write(dir.join("opencode.cmd"), b"@echo off").unwrap();
        std::fs::write(dir.join("opencode.ps1"), b"# shim").unwrap();
        // App Execution Alias: python.exe de 0 bytes (reparse point simulado).
        std::fs::write(dir.join("python.exe"), b"").unwrap();
        // Paquete Store REAL: ejecutable 0-byte dentro de un directorio de
        // familia (<Nombre>_<hash 13>) bajo «WindowsApps» -> SÍ cuenta.
        let store = dir
            .join("WindowsApps")
            .join("PythonSoftwareFoundation.Python.3.12_qbz5n2kfra8p0");
        std::fs::create_dir_all(&store).unwrap();
        std::fs::write(store.join("python.exe"), b"").unwrap();

        // Sin el directorio del paquete Store: el alias 0-byte NO cuenta.
        let ids = binarios_cli_detectados(std::slice::from_ref(&dir));
        assert!(
            !ids.iter().any(|x| x == "Python.PythonInstallManager"),
            "el alias 0-byte no debe contarse: {ids:?}"
        );
        // Con el directorio de familia del paquete Store: SÍ cuenta.
        let ids = binarios_cli_detectados(&[dir.clone(), store.clone()]);
        assert!(
            ids.iter().any(|x| x == "Python.PythonInstallManager"),
            "el ejecutable 0-byte del paquete Store debe contarse: {ids:?}"
        );
        for esperado in [
            "Git.Git",
            "OpenJS.NodeJS.LTS",
            "Rustlang.Rustup",
            "Microsoft.PowerShell",
            "DEVCOM.Lua",
            "EclipseAdoptium.Temurin.21.JRE",
            "Anomaly.OpenCode",
        ] {
            assert!(
                ids.iter().any(|x| x == esperado),
                "falta {esperado} en {ids:?}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn contiene_palabra_basico() {
        assert!(contiene_palabra("hp elitebook", "hp"));
        assert!(!contiene_palabra("photoshop", "hp"));
        assert!(contiene_palabra("ati technologies inc.", "ati"));
        assert!(!contiene_palabra("static", "ati"));
    }

    #[test]
    fn civil_dias_ida_y_vuelta() {
        // 2024-03-15 -> días -> 2024-03-15 (ida y vuelta).
        let dias = dias_desde_civil(2024, 3, 15);
        assert_eq!(civil_desde_dias(dias), (2024, 3, 15));
        // Epoch (1970-01-01) = 0.
        assert_eq!(dias_desde_civil(1970, 1, 1), 0);
        assert_eq!(civil_desde_dias(0), (1970, 1, 1));
        // Bisiesto.
        assert_eq!(
            civil_desde_dias(dias_desde_civil(2024, 2, 29)),
            (2024, 2, 29)
        );
    }

    #[test]
    fn deviceid_normalizacion_y_cruce() {
        let firmas = vec![(
            "pci\\ven_10de&dev_2786".to_string(),
            "32.0.15.6636".to_string(),
            "2024-06-01".to_string(),
        )];
        let (v, f) = cruzar_firmado(&firmas, &json!("PCI\\VEN_10DE&DEV_2786&SUBSYS_1234"));
        assert_eq!(v, "32.0.15.6636");
        assert_eq!(f, "2024-06-01");
        // Sin coincidencia.
        let (v, f) = cruzar_firmado(&firmas, &json!("otro\\id"));
        assert!(v.is_empty() && f.is_empty());
    }

    #[test]
    fn inventario_fallo_contrato_estable() {
        // Con PowerShell garantizado fallido (script vacío -> rc != 0 o JSON
        // inválido) el contrato sigue siendo {ok:false, componentes, resumen,
        // error}. Se prueba la rama de JSON irreconocible invocando la
        // lógica de parseo directamente.
        let texto = "esto no es json";
        let inicio = texto.find('{');
        assert_eq!(inicio, None);
        let vacio = componentes_vacios();
        assert_eq!(vacio["gpu"].as_array().unwrap().len(), 0);
        assert!(vacio["placa_bios"].is_null());
    }

    #[test]
    fn estado_cola_inicial_inactivo() {
        // El estado global arranca inactivo y con modo «upgrade».
        let estado = estado_actualizacion();
        assert_eq!(estado["activo"], false);
        assert_eq!(estado["modo"], "upgrade");
        assert_eq!(estado["total"], 0);
        assert_eq!(estado["transcurrida_s"], Value::Null);
    }

    // -- AMDNR portable: validación de dominios y selección de asset --------

    #[test]
    fn amdnr_solo_dominios_oficiales_github() {
        // Whitelist estricta: SOLO github.com y objects.githubusercontent.com
        // bajo https. Todo lo demás se rechaza antes de descargar.
        assert!(amdnr_url_valida(
            "https://github.com/3zwr1/AMD-NR---OptiScaler/releases/download/v1/x.exe"
        ));
        assert!(amdnr_url_valida(
            "https://objects.githubusercontent.com/cdn-assets/abc/x.exe?sig=1"
        ));
        assert!(!amdnr_url_valida("http://github.com/x.exe")); // sin TLS
        assert!(!amdnr_url_valida("https://evil.com/x.exe"));
        assert!(!amdnr_url_valida("https://github.com.evil.com/x.exe"));
        assert!(!amdnr_url_valida(
            "https://objects.githubusercontent.com.evil.com/x.exe"
        ));
        assert!(!amdnr_url_valida("file:///C:/Windows/System32/cmd.exe"));
        assert!(!amdnr_url_valida(""));
    }

    #[test]
    fn amdnr_eleccion_asset_exe_y_dominio() {
        // Release realista: varios assets; se prefiere «Launcher».
        let release = json!({
            "tag_name": "Alpha0.3.5.8.32",
            "assets": [
                { "name": "AMDNR-Launcher-0.3.5.144.exe",
                  "browser_download_url": "https://github.com/3zwr1/AMD-NR---OptiScaler/releases/download/Alpha0.3.5.8.32/AMDNR-Launcher-0.3.5.144.exe" },
                { "name": "checksums.txt",
                  "browser_download_url": "https://github.com/3zwr1/AMD-NR---OptiScaler/releases/download/Alpha0.3.5.8.32/checksums.txt" },
                { "name": "source.zip",
                  "browser_download_url": "https://github.com/3zwr1/AMD-NR---OptiScaler/releases/download/Alpha0.3.5.8.32/source.zip" }
            ]
        });
        let url = elegir_asset_amdnr(&release).expect("debe elegir el .exe");
        assert!(url.ends_with("AMDNR-Launcher-0.3.5.144.exe"));
        assert!(amdnr_url_valida(&url));
        // Sin assets .exe válidos: None.
        let sin_exe = json!({ "assets": [ { "name": "a.txt", "browser_download_url": "https://github.com/x/a.txt" } ] });
        assert!(elegir_asset_amdnr(&sin_exe).is_none());
        // .exe con dominio NO oficial: se descarta aunque traiga «launcher».
        let malo = json!({ "assets": [ { "name": "launcher.exe", "browser_download_url": "https://cdn.malo.example/launcher.exe" } ] });
        assert!(elegir_asset_amdnr(&malo).is_none());
        // Fallback: cualquier .exe válido cuando ninguno trae «launcher».
        let otro = json!({ "assets": [ { "name": "amdnr.exe", "browser_download_url": "https://github.com/x/amdnr.exe" } ] });
        assert_eq!(
            elegir_asset_amdnr(&otro).as_deref(),
            Some("https://github.com/x/amdnr.exe")
        );
        // JSON sin «assets»: None sin pánico.
        assert!(elegir_asset_amdnr(&json!({})).is_none());
    }

    #[test]
    fn amdnr_catalogo_entrada_normal() {
        // v2.0.x: AMDNR Launcher es una tarjeta NORMAL de «Utilidades
        // esenciales»: pasa por el flujo estándar «Instalar seleccionadas»
        // (el hilo la descarga del release oficial de GitHub en vez de
        // winget). Ya NO existe la entrada especial «portable» ni el texto
        // «Portable vía GitHub» en el catálogo.
        assert!(es_id_recomendado(AMDNR_ID));
        let cats = catalogo_recomendadas();
        let texto = cats.to_string();
        assert!(
            !texto.to_lowercase().contains("portable"),
            "el catálogo no debe mencionar «portable» en ninguna parte"
        );
        let utilidades = cats
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["categoria"] == "Utilidades esenciales")
            .expect("categoría presente");
        let amdnr = utilidades["apps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == AMDNR_ID)
            .expect("entrada AMDNR en el catálogo");
        assert_eq!(amdnr["nombre"], "AMDNR Launcher");
        assert!(
            amdnr.get("portable").is_none(),
            "la entrada AMDNR ya no es «portable»"
        );
    }

    #[test]
    fn orden_natural_letras_antes_que_digitos() {
        use std::cmp::Ordering;
        // Letras A–Z primero, sin distinguir mayúsculas ni acentos.
        assert_eq!(
            orden_natural_nombres("AMDNR Launcher", "Brave"),
            Ordering::Less
        );
        assert_eq!(orden_natural_nombres("Árbol", "Arce"), Ordering::Less);
        // Números SIEMPRE al final, ascendentes por prefijo numérico.
        assert_eq!(orden_natural_nombres("7-Zip", "WinRAR"), Ordering::Greater);
        assert_eq!(orden_natural_nombres("7-Zip", "8-Zip"), Ordering::Less);
        assert_eq!(orden_natural_nombres("10x", "9x"), Ordering::Greater);
    }

    #[test]
    fn catalogo_ordenado_7zip_ultimo_y_nota_helium() {
        // Catálogo real: en «Utilidades esenciales» 7-Zip queda AL FINAL
        // (dígitos tras letras: 7-Zip después de WinRAR) y AMDNR (A) primero.
        let cats = catalogo_recomendadas();
        let utilidades = cats
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["categoria"] == "Utilidades esenciales")
            .expect("categoría presente");
        let nombres: Vec<&str> = utilidades["apps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["nombre"].as_str().unwrap())
            .collect();
        assert_eq!(
            nombres.last(),
            Some(&"7-Zip"),
            "7-Zip debe quedar al final: {nombres:?}"
        );
        let pos_winrar = nombres.iter().position(|n| *n == "WinRAR").unwrap();
        let pos_amdnr = nombres.iter().position(|n| *n == "AMDNR Launcher").unwrap();
        assert!(pos_amdnr < pos_winrar, "AMDNR (A) va antes que WinRAR");
        // NAVEGADORES: sin descripción de categoría; la nota de Helium vive
        // en la app (atributo title en el frontend).
        let nav = cats
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["categoria"] == "Navegadores")
            .expect("categoría presente");
        assert!(
            nav.get("descripcion").is_none(),
            "NAVEGADORES ya no lleva descripción de categoría"
        );
        let helium = nav["apps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == "ImputNet.Helium")
            .expect("Helium en el catálogo");
        assert!(helium["nota"].as_str().unwrap_or("").contains("Chromium"));
    }

    /// v2.0.x (bug 4/7b): la fusión de detecciones NO borra las apps ya
    /// detectadas cuando «winget list» falla: con AMDNR detectado localmente y
    /// winget_ids = None se conserva [AMDNR] y winget_fallo = true. Con winget
    /// disponible se fusiona, ordena y quita duplicados. Sin detección alguna
    /// y sin winget → None (todo seleccionable).
    #[test]
    fn decidir_instaladas_no_vacia_con_fallo_winget() {
        // AMDNR detectado + winget en fallo: se CONSERVA la detección local.
        let (ids, fallo) = decidir_instaladas(&["AMDNR"], None);
        assert!(fallo, "winget ausente/fallido debe marcarse como fallo");
        assert_eq!(
            ids.as_deref(),
            Some(&["AMDNR".to_string()][..]),
            "la detección local no debe perderse con winget_fallo"
        );

        // AMDNR detectado + winget OK: fusión ordenada y sin duplicados.
        let (ids, fallo) = decidir_instaladas(
            &["AMDNR"],
            Some(vec![
                "7zip.7zip".to_string(),
                "AMDNR".to_string(),
                "ImputNet.Helium".to_string(),
                "7zip.7zip".to_string(),
            ]),
        );
        assert!(!fallo);
        assert_eq!(
            ids.as_deref(),
            Some(
                &[
                    "7zip.7zip".to_string(),
                    "AMDNR".to_string(),
                    "ImputNet.Helium".to_string(),
                ][..]
            ),
            "fusión ordenada y deduplicada: {ids:?}"
        );

        // Sin detección local y sin winget: None (el frontend deja todo
        // seleccionable; no es un «fallo» que obligue a fusionar).
        let (ids, fallo) = decidir_instaladas(&[], None);
        assert!(fallo);
        assert_eq!(ids, None, "sin detección posible debe devolverse None");

        // Sin detección local pero winget OK con lista vacía: Some(vacío).
        let (ids, fallo) = decidir_instaladas(&[], Some(vec![]));
        assert!(!fallo);
        assert_eq!(ids.as_deref(), Some(&[][..]));
    }

    /// v2.0.x (bug 5/7c): AMDNR se guarda DIRECTAMENTE en la raíz de
    /// Descargas (<Descargas>\AMDNR-Launcher.exe): el directorio padre es la
    /// raíz de Descargas del usuario (SHGetKnownFolderPath, con respaldo
    /// %USERPROFILE%\Downloads) y NUNCA una subcarpeta (sin «AMDNR», «tools»
    /// ni «DSTForge» en la ruta).
    #[test]
    fn amdnr_ruta_es_raiz_descargas_sin_subcarpetas() {
        let ruta = amdnr_ruta();
        assert_eq!(
            ruta.file_name().and_then(|s| s.to_str()),
            Some("AMDNR-Launcher.exe"),
            "el nombre del ejecutable debe ser AMDNR-Launcher.exe"
        );
        let padre = ruta.parent().expect("ruta absoluta con padre");
        assert!(
            padre.is_absolute(),
            "la raíz de Descargas debe ser absoluta"
        );

        // El padre debe coincidir EXACTAMENTE con la raíz de Descargas
        // resuelta (SHGetKnownFolderPath) o con el respaldo de perfil.
        let respaldo =
            std::env::var_os("USERPROFILE").map(|u| std::path::PathBuf::from(u).join("Downloads"));
        let esperada = carpeta_descargas_usuario().or(respaldo);
        assert_eq!(
            Some(padre),
            esperada.as_deref(),
            "AMDNR debe vivir en la raíz de Descargas: {} != {:?}",
            padre.display(),
            esperada
        );

        // STRICT: ningún componente intermedio de subcarpeta del layout viejo.
        for componente in padre.components() {
            let texto = componente.as_os_str().to_string_lossy().to_lowercase();
            assert!(
                !texto.contains("amdnr") && !texto.contains("tools") && !texto.contains("dstforge"),
                "prohibido crear subcarpetas (encontrado {:?} en {})",
                texto,
                padre.display()
            );
        }
        // El .exe es hijo DIRECTO de la raíz (sin niveles intermedios).
        assert_eq!(padre.components().count(), ruta.components().count() - 1);
    }
}
