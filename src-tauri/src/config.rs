//! DSTForge v2.0.0 — configuración y carpeta de datos persistentes.
//!
//! Réplica en Rust de la lógica de `core/config.py` de DSTForge v1.7.0
//! (solo lectura de datos): carpeta de datos activa, ruta del log, del
//! historial y de la caché del último escaneo, detección de privilegios de
//! administrador y persistencia del estado de la ventana nativa.

use std::io::Write;
use std::path::{Path, PathBuf};

/// Versión de la app (debe coincidir con `tauri.conf.json` y `Cargo.toml`).
pub const APP_VERSION: &str = "2.3.0";

/// Subcarpeta de %LOCALAPPDATA% donde viven los datos de DSTForge.
pub const NOMBRE_CARPETA_APPDATA: &str = "DSTForge";

/// Archivos de datos/respaldos que detecta `GET /api/datos/info`
/// (los que existen se listan; `startup_disabled/` se añade aparte).
pub const ARCHIVOS_DATOS: [&str; 7] = [
    "dstforge_log.txt",
    "dstforge.lock.json",
    "dstforge_history.json",
    "dstforge_startup_backup.json",
    "dstforge_tweaks_backup.json",
    "dstforge_tareas_backup.json",
    "dstforge_last_scan.json",
];

/// Archivo que persiste el estado de la ventana (tamaño, posición, maximizado).
pub const ARCHIVO_ESTADO_VENTANA: &str = "dstforge_window.json";

/// Subcarpeta de inicio deshabilitado (se lista en /api/datos/info si existe).
pub const CARPETA_STARTUP_DISABLED: &str = "startup_disabled";

/// Ruta de la carpeta base: el directorio del ejecutable empaquetado.
fn carpeta_base() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Directorio persistente de datos: override `DSTFORGE_DATA_DIR` ->
/// `%LOCALAPPDATA%\DSTForge` (se crea si falta; si no se puede crear, se
/// devuelve la ruta igualmente, como hace `core/config.py`).
pub fn directorio_datos() -> PathBuf {
    let override_dir = std::env::var("DSTFORGE_DATA_DIR")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    if let Some(dir) = override_dir {
        let ruta = PathBuf::from(dir);
        let _ = std::fs::create_dir_all(&ruta);
        return ruta;
    }
    if let Ok(localappdata) = std::env::var("LOCALAPPDATA") {
        let ruta = Path::new(&localappdata).join(NOMBRE_CARPETA_APPDATA);
        let _ = std::fs::create_dir_all(&ruta);
        return ruta;
    }
    carpeta_base()
}

/// Modo de datos: «portable» si la carpeta de datos coincide con la del
/// ejecutable, «appdata» en cualquier otro caso (compat con `_modo_datos()`).
pub fn modo_datos() -> &'static str {
    let base = normalizar(&carpeta_base());
    let ruta = normalizar(&directorio_datos());
    if base == ruta { "portable" } else { "appdata" }
}

/// Compara rutas de forma insensible a mayúsculas/separadores (Windows).
fn normalizar(ruta: &Path) -> String {
    ruta.to_string_lossy().to_lowercase().replace('/', "\\")
}

/// Ruta de `dstforge_log.txt` (visor de registro de cambios).
pub fn ruta_log() -> PathBuf {
    directorio_datos().join("dstforge_log.txt")
}

/// Ruta de `dstforge_history.json` (gráfica del historial de escaneos).
pub fn ruta_historial() -> PathBuf {
    directorio_datos().join("dstforge_history.json")
}

/// Ruta de `dstforge_last_scan.json` (caché del último escaneo de discos).
pub fn ruta_ultimo_escaneo() -> PathBuf {
    directorio_datos().join("dstforge_last_scan.json")
}

/// Ruta de `dstforge_snapshots.json` (v2.2 lote 8: instantáneas «Antes /
/// Después» del Resumen; archivo propio, nunca toca `dstforge_history.json`).
pub fn ruta_instantaneas() -> PathBuf {
    directorio_datos().join("dstforge_snapshots.json")
}

/// Ruta de `startup_disabled/` dentro de la carpeta de datos.
pub fn ruta_carpeta_startup_disabled() -> PathBuf {
    directorio_datos().join(CARPETA_STARTUP_DISABLED)
}

/// True si el proceso ACTUAL tiene un token elevado de administrador.
///
/// v2.0.x: única fuente de verdad de elevación del proyecto (usada por
/// main.rs, server.rs, ajustes.rs y el endpoint de estado del frontend).
/// Implementación Win32 fiable: `OpenProcessToken` + `GetTokenInformation`
/// con `TokenElevation`, que consulta el token REAL del proceso en lugar de
/// la heurística de `shell32.IsUserAnAdmin` (que puede dar falsos positivos
/// con UAC restrictivo / grupos de administrador sin token elevado).
pub fn es_admin() -> bool {
    #[cfg(target_os = "windows")]
    {
        token_elevation()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Consulta TokenElevation del token del proceso actual (Win32 puro, sin
/// dependencias extra: advapi32/kernel32 están en cualquier Windows).
#[cfg(target_os = "windows")]
fn token_elevation() -> bool {
    use std::mem;

    const TOKEN_QUERY: u32 = 0x0008;
    /// Índice de la clase de información TOKEN_ELEVATION en
    /// GetTokenInformation (winnt.h: TokenElevation = 20).
    const TOKEN_ELEVATION: u32 = 20;

    #[repr(C)]
    struct TOKEN_ELEVATION {
        token_is_elevated: u32,
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(
            process_handle: *mut std::ffi::c_void,
            desired_access: u32,
            token_handle: *mut *mut std::ffi::c_void,
        ) -> i32;
        fn GetTokenInformation(
            token_handle: *mut std::ffi::c_void,
            info_class: u32,
            token_information: *mut std::ffi::c_void,
            length: u32,
            return_length: *mut u32,
        ) -> i32;
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
    }

    unsafe {
        let mut token: *mut std::ffi::c_void = std::ptr::null_mut();
        // GetCurrentProcess devuelve un pseudo-handle (NO se cierra con
        // CloseHandle); el token sí debe cerrarse.
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut info = TOKEN_ELEVATION {
            token_is_elevated: 0,
        };
        let mut devuelto: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TOKEN_ELEVATION,
            &mut info as *mut TOKEN_ELEVATION as *mut std::ffi::c_void,
            mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut devuelto,
        );
        CloseHandle(token);
        ok != 0 && info.token_is_elevated != 0
    }
}

/// Estado de la ventana persistido en `%LOCALAPPDATA%\DSTForge\dstforge_window.json`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
pub struct EstadoVentana {
    /// Posición exterior (física, píxeles) de la esquina superior izquierda.
    pub x: Option<i32>,
    pub y: Option<i32>,
    /// Tamaño interior (físico) de la ventana.
    pub ancho: Option<u32>,
    pub alto: Option<u32>,
    /// Si la ventana estaba maximizada al cerrar.
    #[serde(default)]
    pub maximizado: bool,
}

/// Ruta del archivo de estado de la ventana.
pub fn ruta_estado_ventana() -> PathBuf {
    directorio_datos().join(ARCHIVO_ESTADO_VENTANA)
}

/// Tamaño mínimo garantizado al restaurar la ventana (coincide con
/// `minWidth`/`minHeight` de tauri.conf.json).
pub const ANCHO_MIN_VENTANA: u32 = 960;
pub const ALTO_MIN_VENTANA: u32 = 640;

/// Umbral de coordenada «extrema»: Windows reporta `-32000, -32000` (o
/// valores similares) cuando la ventana está minimizada; cualquier posición
/// por debajo de este umbral se descarta y se usa el centrado por defecto.
const COORDENADA_EXTREMA: i32 = -32_000;

/// Sanee un estado de ventana leído del disco:
/// - descarta pares de coordenadas extremas (minimizada: `-32000, -32000`)
///   poniéndolas a `None` (la ventana arranca centrada, `center: true`);
/// - garantiza `ancho >= 960` y `alto >= 640` (recorta hacia abajo lo que
///   Windows haya reportado de más, y eleva lo que haya de menos).
pub fn sanear_estado(estado: EstadoVentana) -> EstadoVentana {
    let posicion_invalida = estado
        .x
        .is_some_and(|x| x <= COORDENADA_EXTREMA)
        || estado.y.is_some_and(|y| y <= COORDENADA_EXTREMA);
    let (x, y) = if posicion_invalida {
        (None, None)
    } else {
        (estado.x, estado.y)
    };
    let ancho = estado.ancho.map(|w| w.max(ANCHO_MIN_VENTANA));
    let alto = estado.alto.map(|h| h.max(ALTO_MIN_VENTANA));
    EstadoVentana {
        x,
        y,
        ancho,
        alto,
        maximizado: estado.maximizado,
    }
}

/// Carga el estado de la ventana; devuelve `None` si no existe o está
/// corrupto (nunca lanza: el arranque no debe depender de este archivo).
pub fn cargar_estado_ventana() -> Option<EstadoVentana> {
    let ruta = ruta_estado_ventana();
    let texto = std::fs::read_to_string(&ruta).ok()?;
    serde_json::from_str(&texto).ok()
}

/// Guarda el estado de la ventana de forma atómica delegando en la utilidad
/// única del proyecto (`api_common::escribir_json_atomico`): crea el directorio
/// padre, escribe en un temporal único `.{pid}.{seq}.tmp` y renombra encima del
/// destino. Nunca lanza.
pub fn guardar_estado_ventana(estado: &EstadoVentana) {
    let ruta = ruta_estado_ventana();
    if let Ok(texto) = serde_json::to_string_pretty(estado) {
        let _ = crate::api_common::escribir_json_atomico(&ruta, &texto);
    }
}

// ---------------------------------------------------------------------------
// v1.7.0/3C: respaldos exportables (GET /api/datos/exportar_respaldos) y
// respaldo del entorno de IA (GET /api/datos/exportar_entorno_ia)
// ---------------------------------------------------------------------------

/// Ruta de `dstforge_startup_backup.json` dentro de la carpeta de datos activa
/// (coincide con `sistema::ruta_respaldos_startup`).
pub fn ruta_respaldo_inicio() -> PathBuf {
    directorio_datos().join("dstforge_startup_backup.json")
}

/// Ruta de `dstforge_tweaks_backup.json` dentro de la carpeta de datos activa
/// (coincide con `ajustes::ruta_respaldos_tweaks`).
pub fn ruta_respaldos_tweaks() -> PathBuf {
    directorio_datos().join("dstforge_tweaks_backup.json")
}

/// Recorre `startup_disabled/` de forma recursiva (equivalente a `os.walk`):
/// los archivos de cada carpeta se ordenan por nombre y las rutas relativas
/// usan `/` como separador (formato ZIP).
fn walk_startup_disabled(carpeta: &Path, prefijo: &str, salida: &mut Vec<(String, PathBuf)>) {
    let Ok(lectura) = std::fs::read_dir(carpeta) else {
        return; // carpeta ausente o ilegible: no aporta entradas
    };
    let mut entradas: Vec<PathBuf> = lectura.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    entradas.sort();
    for ruta in entradas {
        let nombre = ruta
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        if ruta.is_dir() {
            let sub = if prefijo.is_empty() {
                nombre
            } else {
                format!("{prefijo}/{nombre}")
            };
            walk_startup_disabled(&ruta, &sub, salida);
        } else if ruta.is_file() {
            let relativo = if prefijo.is_empty() {
                nombre
            } else {
                format!("{prefijo}/{nombre}")
            };
            salida.push((format!("{CARPETA_STARTUP_DISABLED}/{relativo}"), ruta));
        }
    }
}

/// `(nombre_dentro_del_zip, ruta)` de los respaldos que existen ahora:
/// dstforge_startup_backup.json, dstforge_tweaks_backup.json,
/// dstforge_tareas_backup.json, dstforge_history.json y el contenido de
/// `startup_disabled/` (si existe).
pub fn respaldos_existentes() -> Vec<(String, PathBuf)> {
    let mut encontrados: Vec<(String, PathBuf)> = Vec::new();
    for ruta in [
        ruta_respaldo_inicio(),
        ruta_respaldos_tweaks(),
        crate::tareas::ruta_respaldo_tareas(),
        ruta_historial(),
    ] {
        if ruta.is_file() {
            if let Some(nombre) = ruta.file_name().and_then(|n| n.to_str()) {
                encontrados.push((nombre.to_string(), ruta));
            }
        }
    }
    let carpeta = ruta_carpeta_startup_disabled();
    if carpeta.is_dir() {
        walk_startup_disabled(&carpeta, "", &mut encontrados);
    }
    encontrados
}

/// Timestamp `%Y%m%d_%H%M%S` para nombres de ZIP (equivalente a
/// `time.strftime("%Y%m%d_%H%M%S")`).
fn marca_zip() -> String {
    crate::api_common::marca_local()
        .replace(' ', "_")
        .replace('-', "")
        .replace(':', "")
}

/// Genera en memoria (deflate) el .zip con los respaldos existentes.
/// Devuelve `(bytes, nombre)` o `None` si aún no existe ningún respaldo
/// (el endpoint lo traduce a un 404 con JSON claro). Los archivos ilegibles
/// se omiten; nunca lanza.
pub fn zip_respaldos() -> Option<(Vec<u8>, String)> {
    let encontrados = respaldos_existentes();
    if encontrados.is_empty() {
        return None;
    }
    let mut buffer: Vec<u8> = Vec::new();
    let mut escritos = 0usize;
    {
        let mut escritor = zip::ZipWriter::new(std::io::Cursor::new(&mut buffer));
        let opciones = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (nombre, ruta) in &encontrados {
            // Archivo ilegible en mitad de la lectura: se omite (el
            // `except OSError` de Python).
            let Ok(contenido) = std::fs::read(ruta) else {
                continue;
            };
            if escritor.start_file(nombre, opciones).is_err() {
                continue;
            }
            if escritor.write_all(&contenido).is_err() {
                continue;
            }
            escritos += 1;
        }
        if escritor.finish().is_err() {
            return None;
        }
    }
    if escritos == 0 {
        return None;
    }
    Some((buffer, format!("dstforge_respaldos_{}.zip", marca_zip())))
}

// ---------------------------------------------------------------------------
// v1.7.0: respaldo post-formateo de la configuración de IA local (OpenCode,
// Strata). ZIP ligero en memoria con SOLO configs JSON/MD — NUNCA modelos
// .gguf ni binarios — más un README con los comandos de reinstalación tras
// formatear Windows.
// ---------------------------------------------------------------------------

/// Texto del README_RESTAURAR.txt incluido en el ZIP del entorno de IA.
/// Réplica fiel de `README_RESTAURAR_IA` de core/config.py (incluidos los
/// tokens literales `%%USERPROFILE%%` y barras invertidas).
pub const README_RESTAURAR_IA: &str = "DSTForge — Respaldo del entorno de IA local\n=========================================\n\nEste ZIP contiene SOLO configuración (JSON/MD): perfiles de OpenCode,\npresets de lanzamiento de Strata y sus lanzadores JSON. NO incluye modelos\n(.gguf), instaladores ni binarios: el peso es mínimo a propósito.\n\nTRAS FORMATEAR WINDOWS — ORDEN DE RESTAURACIÓN\n----------------------------------------------\n1. Instalar Node.js LTS:      winget install --id OpenJS.NodeJS.LTS --exact\n2. Instalar OpenCode:         npm i -g @opencode/cli\n3. Instalar Gemini CLI:       npm i -g @google/gemini-cli\n4. Instalar Strata y Antigravity con winget (o sus instaladores oficiales):\n   winget search strata   ->  winget install --id <ID> --exact\n   winget search antigravity -> winget install --id <ID> --exact\n\nRESTAURAR ESTOS ARCHIVOS\n------------------------\n- opencode.json y AGENTS.md  ->  %USERPROFILE%\\.config\\opencode\\\n- launch-presets\\*.json      ->  %%APPDATA%\\Strata\\launch-presets\\\n- launch\\*.json              ->  %%LOCALAPPDATA%\\Strata\\launch\\\n\nComprueba con:  opencode --version   y   gemini --version\n";

/// `*.json` de `carpeta` como `(nombre_en_zip, ruta)`; [] si la carpeta no
/// existe o es ilegible.
fn listar_json_de(carpeta: &Path, subcarpeta_zip: &str) -> Vec<(String, PathBuf)> {
    let mut encontrados: Vec<(String, PathBuf)> = Vec::new();
    let Ok(lectura) = std::fs::read_dir(carpeta) else {
        return encontrados; // carpeta ausente o ilegible: no aporta entradas
    };
    let mut nombres: Vec<String> = lectura
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .collect();
    nombres.sort();
    for nombre in nombres {
        if !nombre.to_lowercase().ends_with(".json") {
            continue;
        }
        let ruta = carpeta.join(&nombre);
        if ruta.is_file() {
            encontrados.push((format!("{subcarpeta_zip}/{nombre}"), ruta));
        }
    }
    encontrados
}

/// `(nombre_dentro_del_zip, ruta_absoluta)` de las configs de IA que existen
/// ahora (OpenCode en %USERPROFILE%\.config\opencode, presets de Strata en
/// %APPDATA% y lanzadores de Strata en %LOCALAPPDATA%). Solo archivos
/// JSON/MD; nunca modelos ni binarios. Nunca lanza.
pub fn entradas_entorno_ia() -> Vec<(String, PathBuf)> {
    let mut perfiles: Vec<(String, PathBuf)> = Vec::new();
    if let Ok(usuario) = std::env::var("USERPROFILE") {
        let carpeta = Path::new(&usuario).join(".config").join("opencode");
        for nombre in ["opencode.json", "AGENTS.md"] {
            let ruta = carpeta.join(nombre);
            if ruta.is_file() {
                perfiles.push((nombre.to_string(), ruta));
            }
        }
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        let carpeta = Path::new(&appdata).join("Strata").join("launch-presets");
        perfiles.extend(listar_json_de(&carpeta, "launch-presets"));
    }
    if let Ok(localappdata) = std::env::var("LOCALAPPDATA") {
        let carpeta = Path::new(&localappdata).join("Strata").join("launch");
        perfiles.extend(listar_json_de(&carpeta, "launch"));
    }
    perfiles
}

/// Genera en memoria el ZIP ligero `dstforge_entorno_ia_YYYYMMDD.zip` con la
/// configuración de IA local (SOLO JSON/MD, nunca modelos .gguf) y un
/// README_RESTAURAR.txt con los comandos post-formateo. Devuelve
/// `(bytes, nombre)` o `None` si no hay NINGÚN archivo que respaldar (el
/// endpoint lo traduce a 404 con JSON claro). Nunca lanza: cualquier error
/// interno se convierte en `None` (réplica del `except Exception` final).
pub fn exportar_respaldo_entorno_ia() -> Option<(Vec<u8>, String)> {
    let encontrados = entradas_entorno_ia();
    let mut buffer: Vec<u8> = Vec::new();
    let mut escritos = 0usize;
    {
        let mut escritor = zip::ZipWriter::new(std::io::Cursor::new(&mut buffer));
        let opciones = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (nombre, ruta) in &encontrados {
            // Archivo ilegible en mitad de la lectura: se omite.
            let Ok(contenido) = std::fs::read(ruta) else {
                continue;
            };
            if escritor.start_file(nombre, opciones).is_err() {
                continue;
            }
            if escritor.write_all(&contenido).is_err() {
                continue;
            }
            escritos += 1;
        }
        // El README siempre se incluye (aunque no haya configs que respaldar,
        // en cuyo caso el llamador traduce a 404).
        if escritor
            .start_file("README_RESTAURAR.txt", opciones)
            .is_ok()
        {
            let _ = escritor.write_all(README_RESTAURAR_IA.as_bytes());
        }
        if escritor.finish().is_err() {
            return None;
        }
    }
    if escritos == 0 {
        return None;
    }
    let fecha = crate::api_common::marca_local();
    let dia: String = fecha.chars().take(10).filter(|c| *c != '-').collect();
    Some((buffer, format!("dstforge_entorno_ia_{dia}.zip")))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn version_es_la_2() {
        assert_eq!(APP_VERSION, "2.3.0");
    }

    #[test]
    fn carpeta_datos_dentro_de_localappdata() {
        // Con LOCALAPPDATA definido (siempre en Windows), la carpeta de datos
        // debe ser %LOCALAPPDATA%\DSTForge y existir.
        let dir = directorio_datos();
        if std::env::var("LOCALAPPDATA").is_ok() && std::env::var("DSTFORGE_DATA_DIR").is_err() {
            assert!(dir.ends_with("DSTForge"));
            assert!(dir.exists());
        }
    }

    #[test]
    fn estado_ventana_round_trip() {
        let estado = EstadoVentana {
            x: Some(120),
            y: Some(-40),
            ancho: Some(1220),
            alto: Some(820),
            maximizado: false,
        };
        let texto = serde_json::to_string(&estado).unwrap();
        let leido: EstadoVentana = serde_json::from_str(&texto).unwrap();
        assert_eq!(leido.x, Some(120));
        assert_eq!(leido.y, Some(-40));
        assert_eq!(leido.ancho, Some(1220));
        assert!(!leido.maximizado);
    }

    #[test]
    fn estado_ventana_por_defecto_sin_maximizado() {
        // JSON heredado sin la clave «maximizado» debe seguir siendo válido.
        let leido: EstadoVentana = serde_json::from_str(r#"{"x":1,"y":2}"#).unwrap();
        assert!(!leido.maximizado);
    }

    #[test]
    fn sanear_descarta_coordenadas_extremas() {
        // Posición de ventana minimizada (-32000, -32000): se descartan y la
        // ventana arranca centrada (x/y = None).
        let sanado = sanear_estado(EstadoVentana {
            x: Some(-32_000),
            y: Some(-32_000),
            ancho: Some(1220),
            alto: Some(820),
            maximizado: false,
        });
        assert_eq!(sanado.x, None);
        assert_eq!(sanado.y, None);
        assert_eq!(sanado.ancho, Some(1220));
        assert_eq!(sanado.alto, Some(820));
    }

    #[test]
    fn sanear_garantiza_tamaño_minimo() {
        let sanado = sanear_estado(EstadoVentana {
            x: Some(100),
            y: Some(50),
            ancho: Some(10),
            alto: Some(5),
            maximizado: false,
        });
        assert_eq!(sanado.ancho, Some(ANCHO_MIN_VENTANA));
        assert_eq!(sanado.alto, Some(ALTO_MIN_VENTANA));
        // Coordenadas normales intactas.
        assert_eq!(sanado.x, Some(100));
        assert_eq!(sanado.y, Some(50));
    }

    #[test]
    fn sanear_conserva_posicion_normal() {
        let sanado = sanear_estado(EstadoVentana {
            x: Some(-1920), // monitor secundario a la izquierda: válido
            y: Some(-100),
            ancho: None,
            alto: None,
            maximizado: true,
        });
        assert_eq!(sanado.x, Some(-1920));
        assert_eq!(sanado.y, Some(-100));
        assert_eq!(sanado.ancho, None);
        assert!(sanado.maximizado);
    }

    // -- v2.0.x: es_admin() unificado (TokenElevation Win32) ----------------

    #[test]
    fn es_admin_no_lanza_y_es_determinista() {
        // La llamada FFI nunca debe paniquear y el resultado debe ser
        // estable entre llamadas consecutivas (mismo token del proceso).
        let a = es_admin();
        let b = es_admin();
        assert_eq!(a, b, "es_admin() debe ser determinista");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn es_admin_coincide_con_token_elevation_independiente() {
        // Segunda implementación independiente de OpenProcessToken +
        // GetTokenInformation(TokenElevation): si la firma FFI de es_admin()
        // se rompiera (índice de clase, tamaño de struct, accesos), las dos
        // rutas divergirían y este test lo detecta.
        use std::mem;

        #[repr(C)]
        struct TOKEN_ELEVATION {
            token_is_elevated: u32,
        }

        #[link(name = "advapi32")]
        extern "system" {
            fn OpenProcessToken(
                process_handle: *mut std::ffi::c_void,
                desired_access: u32,
                token_handle: *mut *mut std::ffi::c_void,
            ) -> i32;
            fn GetTokenInformation(
                token_handle: *mut std::ffi::c_void,
                info_class: u32,
                token_information: *mut std::ffi::c_void,
                length: u32,
                return_length: *mut u32,
            ) -> i32;
            fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
        }

        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> *mut std::ffi::c_void;
        }

        let esperado = unsafe {
            let mut token: *mut std::ffi::c_void = std::ptr::null_mut();
            if OpenProcessToken(GetCurrentProcess(), 0x0008, &mut token) == 0 {
                false
            } else {
                let mut info = TOKEN_ELEVATION {
                    token_is_elevated: 0,
                };
                let mut devuelto: u32 = 0;
                let ok = GetTokenInformation(
                    token,
                    20, // TokenElevation
                    &mut info as *mut TOKEN_ELEVATION as *mut std::ffi::c_void,
                    mem::size_of::<TOKEN_ELEVATION>() as u32,
                    &mut devuelto,
                );
                CloseHandle(token);
                ok != 0 && info.token_is_elevated != 0
            }
        };
        assert_eq!(
            es_admin(),
            esperado,
            "es_admin() debe coincidir con TokenElevation del proceso actual"
        );
    }
}