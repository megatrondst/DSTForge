//! DSTForge v2.0.0 — motor de limpieza inteligente (pestaña «Limpieza»).
//!
//! Réplica en Rust de:
//!   - `core/limpieza_ops.py`: detección real de cachés SEGURO, recomendaciones
//!     VACIAR/CUIDADO, borrado estricto de la allowlist (`POST /api/clean`),
//!     vaciado de la Papelera (SHEmptyRecycleBinW) y flujo WU con servicio.
//!   - `core/auditor_ia.py`: auditor informativo de modelos IA
//!     (`GET /api/limpieza/auditor_ia`).
//!   - handlers de `limpieza.py`: `/api/clean`, `/api/open_location`,
//!     `/api/datos/abrir_carpeta`, `/api/copy_clipboard`,
//!     `/api/limpieza/papelera_archivo`, `/api/apps/restos`,
//!     `/api/limpieza/instaladores_olvidados`.
//!
//! Contratos JSON idénticos a DSTForge v1.7 (app.js es la fuente de verdad de
//! los call-sites). `DRY_RUN` es siempre `false` (las respuestas incluyen
//! igualmente `dry_run: false` / `simulado: false` por compatibilidad).

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::api_common::{self, bloqueante};
use crate::config;
use crate::server::EstadoServidor;

// ---------------------------------------------------------------------------
// Constantes (core/limpieza_ops.py)
// ---------------------------------------------------------------------------

/// Archivos de sistema que nunca se recomiendan para borrar.
const ARCHIVOS_NO_BORRAR: [&str; 4] = [
    "pagefile.sys",
    "hiberfil.sys",
    "swapfile.sys",
    "dumpstack.log.tmp",
];

/// Cachés Chromium (Brave / Chrome / Edge): tres subcarpetas por perfil.
const CACHES_CHROMIUM: [&str; 3] = ["Cache", "Code Cache", "GPUCache"];

/// __pycache__: profundidad/límite de detección y exclusiones.
const PYCACHE_MAX_PROF: u32 = 6;
const PYCACHE_MAX_ITEMS: usize = 300;
const PYCACHE_EXCLUIR: [&str; 8] = [
    "appdata",
    ".git",
    "node_modules",
    "$recycle.bin",
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
];

/// Mapa objetivo/ruta -> proceso a comprobar (el orden importa: los
/// navegadores antes que apps genéricas como «code»).
const PROCESOS_CONOCIDOS: [(&str, &str); 10] = [
    ("brave", "brave.exe"),
    ("chrome", "chrome.exe"),
    ("edge", "msedge.exe"),
    ("firefox", "firefox.exe"),
    ("opera", "opera.exe"),
    ("vivaldi", "vivaldi.exe"),
    ("discord", "discord.exe"),
    ("steam", "steam.exe"),
    ("epicgameslauncher", "epicgameslauncher.exe"),
    ("code", "code.exe"),
];

/// Marcas de subcategoría (el orden importa: GPU antes que navegadores).
const MARCAS_GPU: [&str; 5] = ["shader", "d3dscache", "glcache", "dxcache", "vkcache"];
const MARCAS_NAVEGADORES: [&str; 7] = [
    "brave", "chrome", "edge", "firefox", "opera", "vivaldi", "discord",
];
const MARCAS_DESCARGA: [&str; 10] = [
    "pip",
    "npm",
    "pnpm",
    "uv",
    "nuget",
    "gradle",
    "yarn",
    "pyinstaller",
    "__pycache__",
    "cargo",
];

/// v2.2 lote 9: marca de redistribuibles de gaming — Steam
/// `_CommonRedist` (la subcarpeta CERRADA `steamapps\common\Steamworks
/// Shared\_CommonRedist`; jamás carpetas de juegos bajo `steamapps\common`).
const MARCAS_GAMING: [&str; 1] = ["_commonredist"];

/// Marcas de bibliotecas de juegos (cualquier archivo dentro se excluye de
/// CUIDADO: pertenece a «Archivos grandes»).
const MARCAS_BIBLIOTECA_JUEGO: [&str; 12] = [
    "steamapps\\common",
    "steamlibrary",
    "epic games",
    "riot games",
    "battlestate games",
    "xboxgames",
    "xbox games",
    "gtavi",
    "rockstar games",
    "gog galaxy",
    "ubisoft",
    "battle.net",
];

/// Instaladores antiguos en Descargas (revisión manual real).
const EXT_INSTALADOR_VIEJO: [&str; 4] = [".exe", ".msi", ".msix", ".iso"];
const DIAS_INSTALADOR_VIEJO: i64 = 30;

/// v1.6.0: categoría informativa «instaladores olvidados»: solo .exe y .msi.
const EXT_INSTALADOR_OLVIDADO: [&str; 2] = [".exe", ".msi"];

/// Umbral de cachés Electron pesadas (VS Code) para revisión manual.
const MIN_BYTES_CACHE_ELECTRON: u64 = 50 * 1024 * 1024;

/// Caché de Windows Update: limpieza con el servicio wuauserv detenido.
const SERVICIO_WU: &str = "wuauserv";

/// Carpetas que NUNCA se ofrecen como restos tras desinstalar (almacenamiento.py).
const RESTOS_EXCLUIR: [&str; 10] = [
    "microsoft",
    "windows",
    "dstforge",
    "packages",
    "packagecache",
    "modifiedwindowsapps",
    "temp",
    "tmp",
    "publishers",
    "programs",
];

// --- Auditor IA (core/auditor_ia.py) ---------------------------------------

const EXT_MODELO: [&str; 2] = [".gguf", ".safetensors"];
const EXT_INCOMPLETA: [&str; 3] = [".part", ".tmp", ".incomplete"];
const UMBRAL_TMP_MODELO: u64 = 50 * 1024 * 1024;
const MAX_ARCHIVOS_IA: usize = 5000;
const CARPETAS_RUNTIME_IA: [&str; 6] = [
    "terminal",
    "components",
    "procs",
    "runtime",
    "install",
    "launch",
];
const MARCAS_CARPETA_MODELO: [&str; 6] = [
    ".ollama",
    ".lmstudio",
    "huggingface",
    "strata",
    "models",
    "modelos",
];

// ---------------------------------------------------------------------------
// Helpers de ruta
// ---------------------------------------------------------------------------

/// Expande `%VAR%` de entorno y `%USER%` (equivale a `expandir_ruta` de
/// core/utils.py).
pub(crate) fn expandir_ruta(ruta: &str) -> String {
    let mut salida = String::with_capacity(ruta.len());
    let bytes: Vec<char> = ruta.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == '%' {
            if let Some(fin) = bytes[i + 1..].iter().position(|&c| c == '%') {
                let var: String = bytes[i + 1..i + 1 + fin].iter().collect();
                let valor = if var.eq_ignore_ascii_case("USER") {
                    std::env::var("USERNAME").unwrap_or_default()
                } else {
                    std::env::var(var.as_str()).unwrap_or_default()
                };
                salida.push_str(&valor);
                i += fin + 2;
                continue;
            }
        }
        salida.push(bytes[i]);
        i += 1;
    }
    salida
}

/// Ruta absoluta (sin resolver symlinks): si es relativa se une al directorio
/// actual, como `os.path.abspath`.
pub(crate) fn abspath(ruta: &str) -> String {
    let p = Path::new(ruta);
    if p.is_absolute() {
        return normaliza_separadores(ruta);
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    normaliza_separadores(&cwd.join(p).to_string_lossy())
}

/// `normcase` de Windows: minúsculas + separadores `\`.
pub(crate) fn normcase(ruta: &str) -> String {
    normaliza_separadores(ruta).to_lowercase()
}

fn normaliza_separadores(ruta: &str) -> String {
    ruta.replace('/', "\\")
}

/// Clave de deduplicación/allowlist: `normcase(abspath(ruta))`.
pub(crate) fn clave_ruta(ruta: &str) -> String {
    normcase(&abspath(ruta))
}

/// Prefijo `\\?\` para rutas de más de 240 caracteres (MAX_PATH), como
/// `_ruta_larga` de limpieza_ops.py.
fn ruta_larga(ruta: &str) -> String {
    let ruta = abspath(ruta);
    if ruta.len() > 240 && !ruta.starts_with("\\\\?\\") {
        format!("\\\\?\\{ruta}")
    } else {
        ruta
    }
}

/// Nombre base de una ruta (componente después del último `\`).
fn basename(ruta: &str) -> String {
    let ruta = ruta.trim_end_matches('\\');
    match ruta.rfind('\\') {
        Some(i) => ruta[i + 1..].to_string(),
        None => ruta.to_string(),
    }
}

/// Carpeta padre de una ruta (componente antes del último `\`).
fn dirname(ruta: &str) -> String {
    let ruta = ruta.trim_end_matches('\\');
    match ruta.rfind('\\') {
        Some(i) => {
            if i == 2 && ruta.starts_with("\\\\") {
                ruta[..i + 1].to_string() // raíz de unidad \\servidor\recurso
            } else if i > 0 {
                ruta[..i].to_string()
            } else {
                String::new()
            }
        }
        None => String::new(),
    }
}

/// Extensión en minúsculas (con punto), como `os.path.splitext(...)[1].lower()`.
fn extension(nombre: &str) -> String {
    match nombre.rfind('.') {
        Some(i) if i > 0 => nombre[i..].to_lowercase(),
        _ => String::new(),
    }
}

/// True si la entrada es symlink/junction/mount point (REPARSE_POINT) — no se
/// desciende ni se cuenta su destino (`_es_enlace` de utils.py).
pub(crate) fn es_enlace(ruta: &str) -> bool {
    use std::os::windows::fs::MetadataExt;
    match std::fs::symlink_metadata(ruta) {
        Ok(meta) => meta.file_attributes() & 0x400 != 0, // FILE_ATTRIBUTE_REPARSE_POINT
        Err(_) => false,
    }
}

/// True si el archivo vive dentro de una biblioteca de juegos conocida
/// (`_es_archivo_juego`, v1.3: sin importar la extensión).
fn es_archivo_juego(ruta: &str) -> bool {
    let ruta_l = normcase(&normaliza_separadores(&Path::new(ruta).to_string_lossy()));
    MARCAS_BIBLIOTECA_JUEGO.iter().any(|m| ruta_l.contains(m))
}

/// fnmatch simple (`*` y `?`); el llamador pasa el nombre en minúsculas.
fn fnmatch_simple(patrones: &[&str], nombre_lower: &str) -> bool {
    patrones.iter().any(|p| coincide_patron(p, nombre_lower))
}

fn coincide_patron(pat: &str, texto: &str) -> bool {
    // Dinámica clásica de glob con soporte de '*' y '?'.
    let p: Vec<char> = pat.chars().collect();
    let t: Vec<char> = texto.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut match_ti = 0usize;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            match_ti = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            match_ti += 1;
            ti = match_ti;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Carpeta Descargas del usuario actual (`_carpeta_descargas`).
fn carpeta_descargas() -> String {
    let perfil = std::env::var("USERPROFILE").unwrap_or_else(|_| "~".to_string());
    format!("{perfil}\\Downloads")
}

/// Tiempo actual en epoch (segundos, con fracción) para umbrales de mtime.
fn ahora_epoch() -> f64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// mtime de una ruta en epoch (segundos); 0.0 si no se puede leer.
fn mtime_epoch(ruta: &str) -> f64 {
    use std::time::UNIX_EPOCH;
    std::fs::metadata(ruta)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Tamaño de un archivo; 0 si no se puede leer.
pub(crate) fn tamano_archivo(ruta: &str) -> u64 {
    std::fs::metadata(ruta).map(|m| m.len()).unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Procesos activos (Toolhelp32): _procesos_en_ejecucion de limpieza_ops.py
// ---------------------------------------------------------------------------

/// Conjunto de nombres de proceso en ejecución (minúsculas) vía Toolhelp32.
/// Devuelve un conjunto vacío si la API no está disponible (nunca lanza).
fn procesos_en_ejecucion() -> HashSet<String> {
    #[repr(C)]
    #[allow(dead_code)]
    struct PROCESSENTRY32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut std::ffi::c_void;
        fn Process32FirstW(snap: *mut std::ffi::c_void, entry: *mut PROCESSENTRY32W) -> i32;
        fn Process32NextW(snap: *mut std::ffi::c_void, entry: *mut PROCESSENTRY32W) -> i32;
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
    }

    let mut nombres = HashSet::new();
    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const INVALID_HANDLE_VALUE: usize = usize::MAX;
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap.is_null() || snap as usize == INVALID_HANDLE_VALUE {
        return nombres;
    }
    unsafe {
        // sin Default: PROCESSENTRY32W contiene un array grande
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dw_size = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut entry) != 0;
        while ok {
            let nombre: Vec<u16> = entry
                .sz_exe_file
                .iter()
                .take_while(|&&c| c != 0)
                .copied()
                .collect();
            let nombre = String::from_utf16_lossy(&nombre).to_lowercase();
            if !nombre.is_empty() {
                nombres.insert(nombre);
            }
            ok = Process32NextW(snap, &mut entry) != 0;
        }
        CloseHandle(snap);
    }
    nombres
}

/// `(nombre_proceso, abierto)` para un ítem de caché; `(None, false)` si no
/// aplica (`_proceso_de_item`): empareja por subcadena contra «nombre + ruta»
/// en minúsculas.
fn proceso_de_item(nombre: &str, ruta: &str, procesos: &HashSet<String>) -> (Option<String>, bool) {
    let texto = format!("{nombre} {ruta}").to_lowercase();
    for (clave, exe) in PROCESOS_CONOCIDOS {
        if texto.contains(clave) {
            return (
                Some(exe.to_string()),
                procesos.contains(&exe.to_lowercase()),
            );
        }
    }
    (None, false)
}

// ---------------------------------------------------------------------------
// Subcategorías de las cachés SEGURO (v1.2)
// ---------------------------------------------------------------------------

/// Subcategoría («sistema»/«navegadores»/«gpu»/«desarrollo»/«gaming») de un
/// ítem de caché SEGURO según su tipo, nombre y ruta (`_subcategoria_de`).
fn subcategoria_de(tipo: &str, nombre: &str, ruta: &str) -> &'static str {
    if tipo == "papelera" {
        return "sistema";
    }
    let texto = format!("{nombre} {ruta}").to_lowercase();
    if MARCAS_GPU.iter().any(|m| texto.contains(m)) {
        return "gpu";
    }
    if MARCAS_NAVEGADORES.iter().any(|m| texto.contains(m)) {
        return "navegadores";
    }
    if MARCAS_DESCARGA.iter().any(|m| texto.contains(m)) {
        return "desarrollo";
    }
    if MARCAS_GAMING.iter().any(|m| texto.contains(m)) {
        return "gaming";
    }
    "sistema"
}

/// v2.2 lote 9: las subcategorías «gpu», «desarrollo» y «gaming» son OPT-IN:
/// «Seleccionar todo» NO las marca automáticamente (el usuario las activa a
/// mano cuando quiera). El resto («sistema», «navegadores») se preselecciona.
fn es_opt_in(subcat: &str) -> bool {
    matches!(subcat, "gpu" | "desarrollo" | "gaming")
}

// ---------------------------------------------------------------------------
// Medición de carpetas (_medir_carpeta / _medir_carpeta_segura)
// ---------------------------------------------------------------------------

/// (bytes, archivos) recursivo SIN comprobar reparse points (respaldo de
/// CARPETAS_LIMPIAZABLES; `_medir_carpeta` de Python).
fn medir_carpeta(ruta: &str) -> (u64, u64) {
    medir(ruta, false)
}

/// (bytes, archivos) recursivo SIN seguir junctions/symlinks
/// (`_medir_carpeta_segura`): los enlaces se omiten por completo.
pub(crate) fn medir_carpeta_segura(ruta: &str) -> (u64, u64) {
    medir(ruta, true)
}

fn medir(ruta: &str, segura: bool) -> (u64, u64) {
    use std::os::windows::fs::MetadataExt;
    let mut tam = 0u64;
    let mut n = 0u64;
    let mut pila = vec![ruta.to_string()];
    while let Some(carpeta) = pila.pop() {
        let Ok(lectura) = std::fs::read_dir(&carpeta) else {
            continue; // sin permiso: se omite la carpeta
        };
        for entry in lectura.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            let attrs = meta.file_attributes();
            if segura && attrs & 0x400 != 0 {
                continue; // junction/symlink: no se desciende ni se cuenta
            }
            if meta.is_dir() {
                pila.push(path.to_string_lossy().to_string());
                continue;
            }
            tam += meta.len();
            n += 1;
        }
    }
    (tam, n)
}

/// Nombres de subcarpetas directas de `padre` que emparejan fnmatch con alguno
/// de los patrones (sin seguir enlaces); `[]` si no existe el padre
/// (`_subdirectorios_de`).
fn subdirectorios_de(padre: &str, patrones: &[&str]) -> Vec<String> {
    let mut salida = Vec::new();
    let Ok(lectura) = std::fs::read_dir(padre) else {
        return salida;
    };
    for entry in lectura.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_dir() || es_enlace(&path.to_string_lossy()) {
            continue;
        }
        let nombre = entry.file_name().to_string_lossy().to_string();
        if fnmatch_simple(patrones, &nombre.to_lowercase()) {
            salida.push(path.to_string_lossy().to_string());
        }
    }
    salida
}

/// Carpetas `__pycache__` bajo `perfil` (profundidad limitada, sin enlaces):
/// `[{ruta, bytes, archivos}]` con tamaño > 0 (`_detectar_pycache`).
fn detectar_pycache(perfil: &str) -> Vec<Value> {
    let mut encontrados = Vec::new();
    if perfil.is_empty() || !Path::new(perfil).is_dir() {
        return encontrados;
    }
    let mut pila = vec![(perfil.to_string(), 0u32)];
    while let Some((carpeta, prof)) = pila.pop() {
        if encontrados.len() >= PYCACHE_MAX_ITEMS || prof >= PYCACHE_MAX_PROF {
            continue;
        }
        let Ok(lectura) = std::fs::read_dir(&carpeta) else {
            continue;
        };
        for entry in lectura.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if !meta.is_dir() || es_enlace(&path.to_string_lossy()) {
                continue;
            }
            let nombre = entry.file_name().to_string_lossy().to_lowercase();
            if PYCACHE_EXCLUIR.contains(&nombre.as_str())
                || nombre.starts_with('.')
                || nombre.starts_with('$')
            {
                continue;
            }
            if nombre == "__pycache__" {
                let (tam, n) = medir_carpeta_segura(&path.to_string_lossy());
                if tam > 0 {
                    encontrados.push(json!({
                        "ruta": path.to_string_lossy(), "bytes": tam, "archivos": n,
                    }));
                }
                continue;
            }
            pila.push((path.to_string_lossy().to_string(), prof + 1));
        }
    }
    encontrados
}

// ---------------------------------------------------------------------------
// Tamaño de la Papelera (SHQueryRecycleBinW, 3 niveles de respaldo)
// ---------------------------------------------------------------------------

/// (bytes, hr) de la papelera de una unidad vía SHQueryRecycleBinW. `ruta`
/// puede ser «C:\» (unidad concreta) o `None` (predeterminada). hr == 0
/// (S_OK) indica dato fiable (`_tamano_papelera_unidad`).
fn tamano_papelera_unidad(ruta: Option<&str>) -> (u64, i32) {
    #[repr(C)]
    #[derive(Default)]
    struct ShQueryRBinInfo {
        cb: u32,
        _reserved: u32,
        total: i64,
        libre: i64,
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHQueryRecycleBinW(root: *const u16, info: *mut ShQueryRBinInfo) -> i32;
    }

    use std::os::windows::ffi::OsStrExt;
    let mut info = ShQueryRBinInfo {
        cb: std::mem::size_of::<ShQueryRBinInfo>() as u32,
        ..Default::default()
    };
    let raiz: Option<Vec<u16>> = ruta.map(|r| {
        std::ffi::OsStr::new(r)
            .encode_wide()
            .chain(Some(0))
            .collect()
    });
    let hr = unsafe {
        SHQueryRecycleBinW(
            raiz.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            &mut info,
        )
    };
    if hr == 0 {
        // S_OK
        return (info.total.max(0) as u64, hr);
    }
    (0, -1)
}

/// Tamaño ocupado TOTAL por la papelera en TODOS los volúmenes (bytes) y
/// número de archivos si se conoce (`_tamano_papelera`): suma unidad a unidad;
/// si ninguna responde, reintenta con la ruta predeterminada y, como último
/// recurso, recorre las carpetas $Recycle.Bin de forma segura.
fn tamano_papelera() -> (u64, Option<u64>) {
    let letras: Vec<String> = ("CDEFGHIJKLMNOPQRSTUVWXYZ")
        .chars()
        .map(|c| format!("{c}:\\"))
        .collect();
    let mut total = 0u64;
    let mut unidades = 0u32;
    for unidad in &letras {
        let (tam, hr) = tamano_papelera_unidad(Some(unidad));
        if hr == 0 {
            total += tam;
            unidades += 1;
        }
    }
    if unidades > 0 {
        return (total, None);
    }
    // Respaldo 1: consulta genérica de la shell.
    let (tam, hr) = tamano_papelera_unidad(None);
    if hr == 0 {
        return (tam, None);
    }
    // Respaldo 2: recorrido seguro de $Recycle.Bin por unidad.
    let mut total = 0u64;
    let mut archivos = 0u64;
    for unidad in &letras {
        let rb = format!("{unidad}$Recycle.Bin");
        if !Path::new(&rb).is_dir() {
            continue;
        }
        let (tam, n) = medir_carpeta_segura(&rb);
        total += tam;
        archivos += n;
    }
    (total, Some(archivos))
}

// ---------------------------------------------------------------------------
// Steam `_CommonRedist` (v2.2 lote 9) — subcarpeta CERRADA por biblioteca
// ---------------------------------------------------------------------------

/// Parseador PURO de `steamapps\libraryfolders.vdf` (VDF de cadenas
/// entrecomilladas): devuelve el valor de cada clave `"path"` declarada.
/// Nunca falla: texto sin rutas => `[]`.
fn parsear_libraryfolders_vdf(texto: &str) -> Vec<String> {
    let mut salida = Vec::new();
    let mut rest = texto;
    while let Some(pos) = rest.find("\"path\"") {
        rest = &rest[pos + "\"path\"".len()..];
        // Primera cadena entrecomillada después de la clave "path".
        let Some(abre) = rest.find('"') else { break };
        let resto = &rest[abre + 1..];
        let Some(cierra) = resto.find('"') else { break };
        let valor = resto[..cierra].trim();
        if !valor.is_empty() {
            salida.push(normaliza_separadores(valor));
        }
    }
    salida
}

/// Letra de unidad de una ruta absoluta (`D:\...` -> «D»); «?» si no la tiene.
fn letra_unidad(ruta: &str) -> String {
    let b: Vec<char> = ruta.chars().collect();
    if b.len() >= 2 && b[1] == ':' && b[0].is_ascii_alphabetic() {
        b[0].to_uppercase().to_string()
    } else {
        "?".to_string()
    }
}

/// Raíces de bibliotecas de Steam: `%ProgramFiles(x86)%\Steam` y cada
/// biblioteca declarada en su `steamapps\libraryfolders.vdf` (si existe).
fn raices_steam() -> Vec<String> {
    let mut raices = Vec::new();
    let pf_x86 = std::env::var("ProgramFiles(x86)")
        .unwrap_or_else(|_| "C:\\Program Files (x86)".to_string());
    let steam = format!("{pf_x86}\\Steam");
    if Path::new(&steam).is_dir() {
        raices.push(steam.clone());
    }
    let vdf = format!("{steam}\\steamapps\\libraryfolders.vdf");
    if let Ok(texto) = std::fs::read_to_string(&vdf) {
        for ruta in parsear_libraryfolders_vdf(&texto) {
            if !ruta.is_empty() && Path::new(&ruta).is_dir() {
                raices.push(ruta);
            }
        }
    }
    raices
}

/// [(nombre, ruta)] de la subcarpeta CERRADA
/// `<raíz>\steamapps\common\Steamworks Shared\_CommonRedist` de cada
/// biblioteca existente (v2.2 lote 9): jamás `steamapps\common\<juego>`.
/// Rutas deduplicadas en minúsculas; si hay varias bibliotecas, el nombre
/// incluye la letra de unidad.
fn rutas_steam_commonredist() -> Vec<(String, String)> {
    const SUF: &str = "\\steamapps\\common\\Steamworks Shared\\_CommonRedist";
    let mut vistos = HashSet::new();
    let mut salida = Vec::new();
    let raices = raices_steam();
    let varias = raices.len() > 1;
    for raiz in &raices {
        let ruta = format!("{raiz}{SUF}");
        if !vistos.insert(normcase(&ruta)) {
            continue; // biblioteca duplicada en el VDF: una sola entrada
        }
        if !Path::new(&ruta).is_dir() {
            continue;
        }
        let nombre = if varias {
            format!(
                "Redistribuibles de Steam (_CommonRedist · {})",
                letra_unidad(raiz)
            )
        } else {
            "Redistribuibles de Steam (_CommonRedist)".to_string()
        };
        salida.push((nombre, ruta));
    }
    salida
}

// ---------------------------------------------------------------------------
// Detección real de cachés SEGURO (_detectar_caches_seguro)
// ---------------------------------------------------------------------------

/// Cachés reales del sistema y del usuario actual (independientes del
/// escaneo principal). Omite ítems inexistentes o con 0 B.
/// Catálogo CERRADO de cachés de shaders de GPU reconstruibles (v2.0.x):
/// rutas bajo %LOCALAPPDATA% que Windows/los drivers regeneran solos tras
/// borrarlas (DirectX D3DSCache, NVIDIA DXCache/GLCache/NV_Cache, AMD
/// DxCache/GLCache/DxcCache/VkCache, Intel ShaderCache). El borrado solo
/// toca estas rutas y omite los archivos en uso (`en_uso`).
fn caches_gpu_shaders(local: &str) -> Vec<(&'static str, String)> {
    vec![
        ("DirectX Shader Cache", format!("{local}\\D3DSCache")),
        (
            "AMD Shader Cache (DxCache)",
            format!("{local}\\AMD\\DxCache"),
        ),
        (
            "AMD Shader Cache (GLCache)",
            format!("{local}\\AMD\\GLCache"),
        ),
        (
            "AMD Shader Cache (DxcCache)",
            format!("{local}\\AMD\\DxcCache"),
        ),
        (
            "AMD Shader Cache (VkCache)",
            format!("{local}\\AMD\\VkCache"),
        ),
        (
            "NVIDIA Shader Cache (DXCache)",
            format!("{local}\\NVIDIA\\DXCache"),
        ),
        (
            "NVIDIA Shader Cache (GLCache)",
            format!("{local}\\NVIDIA\\GLCache"),
        ),
        (
            "NVIDIA Shader Cache (NV_Cache)",
            format!("{local}\\NVIDIA\\NV_Cache"),
        ),
        (
            "NVIDIA Shader Cache (NV_Cache · Corporation)",
            format!("{local}\\NVIDIA Corporation\\NV_Cache"),
        ),
        ("Intel Shader Cache", format!("{local}\\Intel\\ShaderCache")),
    ]
}

fn detectar_caches_seguro(procesos: &HashSet<String>) -> Vec<Value> {
    let mut items: Vec<Value> = Vec::new();
    let admin = config::es_admin();
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let roaming = std::env::var("APPDATA").unwrap_or_default();
    let unidad_sistema = api_common::unidad_sistema();

    // v2.2 I8: se recolectan primero las candidatas existentes y se MIDEN
    // en paralelo (pool global de rayon) al final; antes cada carpeta se
    // recorría en serie una tras otra.
    let mut candidatos: Vec<(String, String, bool)> = Vec::new();
    let mut agregar = |nombre: &str, ruta: &str, requiere_admin: bool| {
        if !Path::new(ruta).is_dir() {
            return; // ítem inexistente: omitir
        }
        candidatos.push((
            nombre.to_string(),
            ruta.to_string(),
            requiere_admin && !admin,
        ));
    };

    // 1) Papelera de TODOS los volúmenes: tamaño real vía API; se vacía con
    //    SHEmptyRecycleBinW (SHERB_NOCONFIRMATION|NOPROGRESSUI|NOSOUND).
    let (tam_papelera, n_papelera) = tamano_papelera();
    if tam_papelera > 0 {
        items.push(json!({
            "nombre": "Papelera de reciclaje (todos los volúmenes)",
            "ruta": "",
            "bytes": tam_papelera, "archivos": n_papelera.unwrap_or(0),
            "tipo": "papelera", "requiere_admin": false,
        }));
    }

    // 2) Temporales del usuario actual.
    let temp_usuario = std::env::var("LOCALAPPDATA")
        .map(|l| format!("{l}\\Temp"))
        .unwrap_or_else(|_| {
            std::env::var("TEMP").unwrap_or_else(|_| "C:\\Windows\\Temp".to_string())
        });
    agregar("Archivos temporales del usuario", &temp_usuario, false);

    // 3) Temporales del sistema (requieren Administrador).
    agregar(
        "Archivos temporales del sistema",
        &format!("{unidad_sistema}Windows\\Temp"),
        true,
    );
    agregar(
        "Caché de Windows Update",
        &format!("{unidad_sistema}Windows\\SoftwareDistribution\\Download"),
        true,
    );

    // 4) Navegadores Chromium: todos los perfiles (Default y Profile *) con sus
    //    tres cachés reales.
    if !local.is_empty() {
        for (carpeta_app, nombre) in [
            (
                format!("{local}\\BraveSoftware\\Brave-Browser\\User Data"),
                "Brave",
            ),
            (format!("{local}\\Google\\Chrome\\User Data"), "Chrome"),
            (format!("{local}\\Microsoft\\Edge\\User Data"), "Edge"),
        ] {
            if !Path::new(&carpeta_app).is_dir() {
                continue;
            }
            for perfil in subdirectorios_de(&carpeta_app, &["default", "profile *"]) {
                let nombre_perfil = basename(&perfil);
                for sub in CACHES_CHROMIUM {
                    agregar(
                        &format!("Caché {nombre} ({nombre_perfil}\\{sub})"),
                        &format!("{perfil}\\{sub}"),
                        false,
                    );
                }
            }
        }
    }

    // 5) Firefox: cache2 de cada perfil declarado.
    if !local.is_empty() {
        let firefox_profiles = format!("{local}\\Mozilla\\Firefox\\Profiles");
        for perfil in subdirectorios_de(&firefox_profiles, &["*"]) {
            agregar(
                &format!("Caché Firefox ({})", basename(&perfil)),
                &format!("{perfil}\\cache2"),
                false,
            );
        }
    }

    // 6) Discord (Electron): Cache / Code Cache / GPUCache.
    if !roaming.is_empty() {
        for sub in CACHES_CHROMIUM {
            agregar(
                &format!("Caché Discord ({sub})"),
                &format!("{roaming}\\discord\\{sub}"),
                false,
            );
        }
    }

    // 7) Cachés de shaders de GPU (DirectX, AMD, NVIDIA, Intel).
    if !local.is_empty() {
        for (nombre, ruta) in caches_gpu_shaders(&local) {
            agregar(nombre, &ruta, false);
        }
    }

    // 8) Cachés de desarrollo regenerables (+ pnpm, uv y Gradle). El store de
    //    contenido de pnpm NO se toca: solo su caché de metadatos.
    if !local.is_empty() {
        for (nombre, ruta) in [
            ("Caché de pip", format!("{local}\\pip\\cache")),
            ("Caché de npm (Local)", format!("{local}\\npm-cache")),
            ("Caché de pnpm", format!("{local}\\pnpm-cache")),
            ("Caché de uv", format!("{local}\\uv\\cache")),
            ("Caché de NuGet (v3)", format!("{local}\\NuGet\\v3-cache")),
            ("Caché de NuGet (clásica)", format!("{local}\\NuGet\\Cache")),
            ("Caché de Yarn", format!("{local}\\Yarn\\Cache")),
            ("Caché de PyInstaller", format!("{local}\\pyinstaller")),
        ] {
            agregar(nombre, &ruta, false);
        }
    }
    if !roaming.is_empty() {
        agregar(
            "Caché de npm (Roaming)",
            &format!("{roaming}\\npm-cache"),
            false,
        );
    }
    let perfil = std::env::var("USERPROFILE").unwrap_or_default();
    if !perfil.is_empty() {
        agregar(
            "Caché de Gradle",
            &format!("{perfil}\\.gradle\\caches"),
            false,
        );
        // v2.2 lote 9: caché de registro de Cargo (opt-in «desarrollo»).
        agregar(
            "Caché de Cargo",
            &format!("{perfil}\\.cargo\\registry\\cache"),
            false,
        );
    }

    // 8c) Redistribuibles de Steam `_CommonRedist` (v2.2 lote 9, opt-in
    //     «gaming»): SOLO la subcarpeta cerrada
    //     `steamapps\common\Steamworks Shared\_CommonRedist` de la
    //     instalación principal y de cada biblioteca del VDF; jamás las
    //     carpetas de juegos bajo `steamapps\common`.
    for (nombre, ruta) in rutas_steam_commonredist() {
        agregar(&nombre, &ruta, false);
    }

    // 8b) __pycache__ temporales del perfil del usuario (profundidad limitada).
    for pyc in detectar_pycache(&perfil) {
        let padre = dirname(pyc["ruta"].as_str().unwrap_or(""));
        let padre = if padre.is_empty() {
            "?"
        } else {
            &basename(&padre)
        };
        items.push(json!({
            "nombre": format!("Caché __pycache__ ({padre})"),
            "ruta": pyc["ruta"], "bytes": pyc["bytes"], "archivos": pyc["archivos"],
            "tipo": "pycache", "requiere_admin": false,
        }));
    }

    // 9) Volcados de fallos (CrashDumps): `%LOCALAPPDATA%` del usuario
    // corriente, así que NO requiere Administrador (MEN-02: el flag True
    // marcaba la carpeta del usuario como needing elevación).
    if !local.is_empty() {
        agregar(
            "Volcados de fallos (CrashDumps)",
            &format!("{local}\\CrashDumps"),
            false,
        );
    }

    // 10) Caché de Delivery Optimization (solo si la ruta es accesible).
    agregar("Caché de Delivery Optimization", &format!(
            "{unidad_sistema}Windows\\ServiceProfiles\\NetworkService\\AppData\\Local\\Microsoft\\Windows\\DeliveryOptimization\\Cache"
        ), true);

    // Medición PARALELA de todas las candidatas (v2.2 I8) con orden
    // determinista (se conserva el orden de recolección) y construcción de ítems.
    use rayon::prelude::*;
    let medidas: Vec<(u64, u64)> = candidatos
        .par_iter()
        .map(|(_, ruta, _)| medir_carpeta_segura(ruta))
        .collect();
    for ((nombre, ruta, requiere_admin), &(tam, n)) in candidatos.iter().zip(medidas.iter()) {
        if tam == 0 {
            continue; // vacío (0 B): omitir
        }
        let (exe, abierto) = proceso_de_item(nombre, ruta, procesos);
        items.push(json!({
            "nombre": nombre, "ruta": ruta, "bytes": tam, "archivos": n,
            "tipo": "directorio", "requiere_admin": *requiere_admin,
            "proceso": exe, "proceso_abierto": abierto,
        }));
    }
    items
}

// ---------------------------------------------------------------------------
// Fuentes CUIDADO (v1.2): instaladores antiguos, volcados, Electron
// ---------------------------------------------------------------------------

/// Instaladores antiguos (> `dias` días) en Descargas: candidatos reales de
/// revisión manual (CUIDADO). Solo el nivel directo de la carpeta.
fn instaladores_viejos_descargas(dias: i64) -> Vec<Value> {
    let carpeta = carpeta_descargas();
    let mut encontrados = Vec::new();
    let limite = ahora_epoch() - (dias as f64) * 86400.0;
    let Ok(lectura) = std::fs::read_dir(&carpeta) else {
        return encontrados;
    };
    for entry in lectura.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() || es_enlace(&path.to_string_lossy()) {
            continue;
        }
        let nombre = entry.file_name().to_string_lossy().to_string();
        let ext = extension(&nombre);
        if !EXT_INSTALADOR_VIEJO.contains(&ext.as_str()) {
            continue;
        }
        use std::os::windows::fs::MetadataExt;
        let mtime = meta.last_write_time() as f64 - 11_644_473_600_000_000_000.0; // 100ns -> epoch
        let mtime = mtime / 10_000_000.0;
        if mtime <= limite {
            encontrados.push(json!({
                "nombre": nombre, "ruta": path.to_string_lossy(),
                "bytes": meta.len(), "archivos": 1, "tipo": "archivo",
                "motivo": format!("instalador antiguo (> {dias} días)"),
            }));
        }
    }
    encontrados.sort_by(|a, b| {
        b["bytes"]
            .as_u64()
            .unwrap_or(0)
            .cmp(&a["bytes"].as_u64().unwrap_or(0))
    });
    encontrados
}

/// Instaladores (.exe/.msi) más antiguos de `dias` días en Descargas
/// (`listar_instaladores_olvidados`, v1.6.0): solo el nivel directo; nunca
/// lanza. El envío es SIEMPRE a la Papelera.
pub fn listar_instaladores_olvidados(dias: i64, carpeta: Option<&str>) -> Vec<Value> {
    let carpeta = carpeta.map(String::from).unwrap_or_else(carpeta_descargas);
    let dias = dias.max(1);
    let limite = ahora_epoch() - (dias as f64) * 86400.0;
    let mut encontrados = Vec::new();
    let Ok(lectura) = std::fs::read_dir(&carpeta) else {
        return encontrados;
    };
    for entry in lectura.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() || es_enlace(&path.to_string_lossy()) {
            continue;
        }
        let nombre = entry.file_name().to_string_lossy().to_string();
        let ext = extension(&nombre);
        if !EXT_INSTALADOR_OLVIDADO.contains(&ext.as_str()) {
            continue;
        }
        let mtime = mtime_epoch(&path.to_string_lossy());
        if mtime <= limite {
            encontrados.push(json!({
                "nombre": nombre, "ruta": path.to_string_lossy(),
                "bytes": meta.len(), "archivos": 1, "tipo": "archivo",
                "dias": ((ahora_epoch() - mtime) / 86400.0) as i64,
                "motivo": format!("instalador olvidado (> {dias} días)"),
            }));
        }
    }
    encontrados.sort_by(|a, b| {
        b["bytes"]
            .as_u64()
            .unwrap_or(0)
            .cmp(&a["bytes"].as_u64().unwrap_or(0))
    });
    encontrados
}

/// Volcados de memoria del sistema (Minidump y MEMORY.DMP) si existen:
/// candidatos reales de revisión manual (CUIDADO).
fn volcados_memoria() -> Vec<Value> {
    let unidad = api_common::unidad_sistema();
    let mut encontrados = Vec::new();
    let minidump = format!("{unidad}Windows\\Minidump");
    if Path::new(&minidump).is_dir() {
        let (tam, n) = medir_carpeta_segura(&minidump);
        if tam > 0 {
            encontrados.push(json!({
                "nombre": "Volcados de memoria (Minidump)", "ruta": minidump,
                "bytes": tam, "archivos": n, "tipo": "directorio",
                "motivo": "volcado de memoria del sistema",
            }));
        }
    }
    let memdmp = format!("{unidad}Windows\\MEMORY.DMP");
    if Path::new(&memdmp).is_file() {
        let tam = tamano_archivo(&memdmp);
        if tam > 0 {
            encontrados.push(json!({
                "nombre": "Volcado de memoria (MEMORY.DMP)", "ruta": memdmp,
                "bytes": tam, "archivos": 1, "tipo": "archivo",
                "motivo": "volcado de memoria del sistema",
            }));
        }
    }
    encontrados
}

/// Cachés pesadas de apps Electron (VS Code: Code\Cache y Code\CachedData)
/// marcadas para revisión manual (CUIDADO); umbral
/// `_MIN_BYTES_CACHE_ELECTRON`.
fn cache_electron_cuidado(procesos: &HashSet<String>) -> Vec<Value> {
    let roaming = std::env::var("APPDATA").unwrap_or_default();
    let mut encontrados = Vec::new();
    if roaming.is_empty() {
        return encontrados;
    }
    for (sub, nombre) in [
        ("Cache", "Caché de VS Code (Cache)"),
        ("CachedData", "Caché de VS Code (CachedData)"),
    ] {
        let ruta = format!("{roaming}\\Code\\{sub}");
        if !Path::new(&ruta).is_dir() {
            continue;
        }
        let (tam, _n) = medir_carpeta_segura(&ruta);
        if tam < MIN_BYTES_CACHE_ELECTRON {
            continue;
        }
        let (exe, abierto) = proceso_de_item(nombre, &ruta, procesos);
        encontrados.push(json!({
            "nombre": nombre, "ruta": ruta, "bytes": tam, "archivos": 0,
            "tipo": "directorio", "proceso": exe, "proceso_abierto": abierto,
            "motivo": "caché Electron pesada — revisión manual",
        }));
    }
    encontrados
}

// ---------------------------------------------------------------------------
// Recomendaciones (recomendar): VACIAR (SEGURO) y CUIDADO, sin duplicados
// ---------------------------------------------------------------------------

/// Recomendaciones accionables del escaneo `res` (forma Rust: `datos` es
/// `{seccion: {bytes, archivos}}`, `grandes` son `{bytes, ruta}` y `apps` son
/// `[{nombre, total, componentes: [{tipo, ruta, bytes}]}]`).
///
/// Cada ítem incluye `indice` (su posición en la lista, que coincide con la
/// allowlist del escaneo) para poder seleccionarlo desde el frontend.
pub fn recomendar(res: &Value) -> Vec<Value> {
    let procesos = procesos_en_ejecucion();
    let mut recs: Vec<Value> = Vec::new();

    // 1) Cachés reales del sistema y del usuario actual -> seguras para vaciar.
    //    Se detectan SIEMPRE (independientemente de la subcarpeta escaneada).
    let mut seguro = detectar_caches_seguro(&procesos);
    if seguro.is_empty() {
        // Respaldo: carpetas limpiables clásicas (>5 MB) si no hay cachés.
        let temp_usuario = std::env::var("TEMP")
            .unwrap_or_else(|_| "C:\\Users\\%USER%\\AppData\\Local\\Temp".to_string());
        for (nombre, ruta) in [
            (
                "Caché de Windows Update",
                "C:\\Windows\\SoftwareDistribution\\Download".to_string(),
            ),
            (
                "Archivos temporales del sistema",
                "C:\\Windows\\Temp".to_string(),
            ),
            ("Carpeta Temp del usuario", temp_usuario),
            ("Papelera de reciclaje (C:)", "C:\\$Recycle.Bin".to_string()),
        ] {
            let ruta = expandir_ruta(&ruta);
            if !Path::new(&ruta).is_dir() {
                continue;
            }
            let (tam, n) = medir_carpeta(&ruta);
            if tam > 5 * 1024 * 1024 {
                // solo si vale la pena (>5 MB)
                seguro.push(json!({
                    "nombre": nombre, "ruta": ruta, "bytes": tam, "archivos": n,
                    "tipo": "directorio", "requiere_admin": false,
                }));
            }
        }
    }
    for it in &seguro {
        let nombre = it["nombre"].as_str().unwrap_or("");
        let ruta = it["ruta"].as_str().unwrap_or("");
        let tipo = it["tipo"].as_str().unwrap_or("directorio");
        let subcat = subcategoria_de(tipo, nombre, ruta);
        let (exe, abierto) = proceso_de_item(nombre, ruta, &procesos);
        recs.push(json!({
            "nivel": "VACIAR", "nombre": nombre, "ruta": ruta,
            "bytes": it["bytes"], "archivos": it["archivos"], "tipo": tipo,
            "subcategoria": subcat,
            // v2.2 lote 9: gpu/desarrollo/gaming son opt-in: «Seleccionar
            // todo» del frontend NO los marca automáticamente.
            "opt_in": es_opt_in(subcat),
            "requiere_admin": it.get("requiere_admin").and_then(Value::as_bool).unwrap_or(false),
            "proceso": exe, "proceso_abierto": abierto,
        }));
    }

    // Rutas ya cubiertas por el modo SEGURO: CUIDADO no las repite.
    let mut vistas: HashSet<String> = HashSet::new();
    for r in &recs {
        let ruta = r["ruta"].as_str().unwrap_or("");
        if !ruta.is_empty() {
            vistas.insert(clave_ruta(ruta));
        }
    }
    let duplicada = |ruta: &str, vistas: &HashSet<String>| vistas.contains(&clave_ruta(ruta));

    // 2) Archivos grandes individuales -> CUIDADO (se borra el archivo suelto).
    //    Los críticos de Windows se marcan con 'no_borrar'; se excluye
    //    CUALQUIER archivo de bibliotecas de juegos conocidas.
    let grandes: Vec<&Value> = res
        .get("grandes")
        .and_then(Value::as_array)
        .map(|a| a.iter().collect())
        .unwrap_or_default();
    let grandes_filtrados: Vec<&&Value> = grandes
        .iter()
        .filter(|g| !es_archivo_juego(g["ruta"].as_str().unwrap_or("")))
        .collect();
    for g in grandes_filtrados.iter().take(10) {
        let ruta = g["ruta"].as_str().unwrap_or("");
        if duplicada(ruta, &vistas) {
            continue;
        }
        vistas.insert(clave_ruta(ruta));
        let critico = ARCHIVOS_NO_BORRAR.contains(&basename(ruta).to_lowercase().as_str());
        recs.push(json!({
            "nivel": "CUIDADO", "nombre": basename(ruta), "ruta": ruta,
            "bytes": g["bytes"], "archivos": 1, "tipo": "archivo",
            "no_borrar": critico,
        }));
    }

    // 3) Cachés de apps/juegos detectadas -> CUIDADO (vacía su contenido).
    let apps: Vec<&Value> = res
        .get("apps")
        .and_then(Value::as_array)
        .map(|a| a.iter().take(20).collect())
        .unwrap_or_default();
    for a in apps {
        let Some(componentes) = a.get("componentes").and_then(Value::as_array) else {
            continue;
        };
        for c in componentes {
            let tipo = c["tipo"].as_str().unwrap_or("");
            let ruta = c["ruta"].as_str().unwrap_or("");
            let bytes = c["bytes"].as_u64().unwrap_or(0);
            if (tipo.to_lowercase().contains("cach") || ruta.to_lowercase().contains("cache"))
                && bytes > 50 * 1024 * 1024
            {
                if duplicada(ruta, &vistas) {
                    continue;
                }
                vistas.insert(clave_ruta(ruta));
                let (exe, abierto) =
                    proceso_de_item(&format!("Caché de {}", a["nombre"]), ruta, &procesos);
                recs.push(json!({
                    "nivel": "CUIDADO",
                    "nombre": format!("Caché de {}", a["nombre"].as_str().unwrap_or("")),
                    "ruta": ruta, "bytes": bytes, "archivos": 0, "tipo": "directorio",
                    "proceso": exe, "proceso_abierto": abierto,
                }));
            }
        }
    }

    // 4) Candidatos reales de revisión manual: instaladores antiguos en
    //    Descargas, volcados de memoria y cachés Electron pesadas.
    let agregar_cuidado = |it: &Value, recs: &mut Vec<Value>, vistas: &mut HashSet<String>| {
        let ruta = it["ruta"].as_str().unwrap_or("");
        if ruta.is_empty() || duplicada(ruta, vistas) {
            return;
        }
        vistas.insert(clave_ruta(ruta));
        recs.push(json!({
            "nivel": "CUIDADO", "nombre": it["nombre"], "ruta": ruta,
            "bytes": it["bytes"], "archivos": it.get("archivos").and_then(Value::as_u64).unwrap_or(0),
            "tipo": it.get("tipo").and_then(Value::as_str).unwrap_or("directorio"),
            "proceso": it.get("proceso").cloned().unwrap_or(Value::Null),
            "proceso_abierto": it.get("proceso_abierto").and_then(Value::as_bool).unwrap_or(false),
            "motivo": it.get("motivo").cloned().unwrap_or(Value::Null),
        }));
    };
    for it in instaladores_viejos_descargas(DIAS_INSTALADOR_VIEJO)
        .iter()
        .take(20)
    {
        agregar_cuidado(it, &mut recs, &mut vistas);
    }
    for it in volcados_memoria() {
        agregar_cuidado(&it, &mut recs, &mut vistas);
    }
    for it in cache_electron_cuidado(&procesos) {
        agregar_cuidado(&it, &mut recs, &mut vistas);
    }

    // VACIAR primero y CUIDADO después (orden de la allowlist del escaneo).
    let por_bytes = |a: &Value, b: &Value| {
        b["bytes"]
            .as_u64()
            .unwrap_or(0)
            .cmp(&a["bytes"].as_u64().unwrap_or(0))
    };
    let mut vaciar: Vec<Value> = recs
        .iter()
        .filter(|r| r["nivel"] == "VACIAR")
        .cloned()
        .collect();
    let mut cuidado: Vec<Value> = recs
        .iter()
        .filter(|r| r["nivel"] == "CUIDADO")
        .cloned()
        .collect();
    vaciar.sort_by(por_bytes);
    cuidado.sort_by(por_bytes);
    let mut todos = vaciar;
    todos.extend(cuidado);
    for (i, r) in todos.iter_mut().enumerate() {
        r["indice"] = json!(i);
    }
    todos
}

// ---------------------------------------------------------------------------
// Motor de borrado estricto (solo rutas ya inspeccionadas en la allowlist)
// ---------------------------------------------------------------------------

/// Borra SOLO el contenido interno de `ruta`; la carpeta raíz se conserva.
/// Recorre sin seguir junctions/symlinks y clasifica los errores en «en uso»
/// (ERROR_SHARING_VIOLATION 32 / ERROR_LOCK_VIOLATION 33) y «permisos».
/// Devuelve (bytes_liberados, archivos_borrados, omitidos_permisos, omitidos_en_uso).
fn vaciar_contenido(ruta: &str) -> (u64, u64, u64, u64) {
    let mut liberado = 0u64;
    let mut borrados = 0u64;
    let mut om_permisos = 0u64;
    let mut om_en_uso = 0u64;

    let entradas = match std::fs::read_dir(ruta) {
        Ok(it) => it.collect::<Vec<_>>(),
        Err(e) => {
            if en_uso(&e) {
                return (0, 0, 0, 1);
            }
            return (0, 0, 1, 0);
        }
    };

    for entry in entradas.into_iter().flatten() {
        let path = entry.path();
        let destino = ruta_larga(&path.to_string_lossy());
        let reparse = es_enlace(&path.to_string_lossy());
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            om_permisos += 1;
            continue;
        };

        if meta.is_dir() {
            if reparse {
                continue; // junction/symlink: omitir sin tocar su destino
            }
            let (b, n, bp, bu) = vaciar_contenido(&path.to_string_lossy());
            liberado += b;
            borrados += n;
            om_permisos += bp;
            om_en_uso += bu;
            match std::fs::remove_dir(&destino) {
                Ok(()) => borrados += 1,
                Err(e) => {
                    if en_uso(&e) {
                        om_en_uso += 1;
                    } else {
                        om_permisos += 1;
                    }
                }
            }
        } else {
            if reparse {
                continue; // symlink a archivo: no se toca el destino
            }
            let tam = meta.len();
            match std::fs::remove_file(&destino) {
                Ok(()) => {
                    liberado += tam;
                    borrados += 1;
                }
                Err(e) => {
                    if en_uso(&e) {
                        om_en_uso += 1;
                    } else {
                        om_permisos += 1;
                    }
                }
            }
        }
    }

    (liberado, borrados, om_permisos, om_en_uso)
}

/// True si el error de IO corresponde a un bloqueo por otro proceso
/// (ERROR_SHARING_VIOLATION 32 / ERROR_LOCK_VIOLATION 33).
fn en_uso(e: &std::io::Error) -> bool {
    matches!(e.raw_os_error(), Some(32) | Some(33))
}

/// Vacía la Papelera con SHEmptyRecycleBinW(None, None, 0x7). Se consideran
/// éxito tanto 0 (S_OK) como -2147418113 (0x8000FFFF, E_UNEXPECTED: papelera
/// ya vacía o no disponible en la unidad).
fn vaciar_papelera() -> bool {
    #[link(name = "shell32")]
    extern "system" {
        fn SHEmptyRecycleBinW(hwnd: *mut std::ffi::c_void, raiz: *const u16, flags: u32) -> i32;
    }
    // SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND (0x7):
    // vacía TODOS los volúmenes sin confirmación, sin UI ni sonido.
    let hr = unsafe { SHEmptyRecycleBinW(std::ptr::null_mut(), std::ptr::null(), 0x0000_0007) };
    hr == 0 || hr == -2147418113
}

/// True si la ruta es la caché de descargas de Windows Update
/// (...\\SoftwareDistribution\\Download), normalizada sin mayúsculas.
fn es_cache_windows_update(ruta: &str) -> bool {
    if ruta.is_empty() {
        return false;
    }
    let ruta = normcase(&abspath(ruta));
    ruta.ends_with("softwaredistribution\\download")
}

/// Vacía la caché de Windows Update usando la orquestación ÚNICA
/// `sistema::purgar_wu_con_servicio` (v2.2 I2): net stop -> vaciar ->
/// net start SIEMPRE (aunque el vaciado falle); los pasos del servicio se
/// auditan en dstforge_log.txt por la propia orquestación.
fn limpiar_cache_wu(it: &Value) -> Value {
    let nombre = it["nombre"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("Caché de Windows Update");
    let ruta = it["ruta"].as_str().unwrap_or("");
    let marca = api_common::marca_local();

    let purga = crate::sistema::purgar_wu_con_servicio(|| vaciar_contenido(ruta));
    let (rc_stop, rc_start) = (purga.rc_stop, purga.rc_start);
    let (liberado, borrados, om_p, om_u) = purga.datos;

    let mut resultado = "error";
    if liberado > 0 || borrados > 0 {
        resultado = "eliminado";
    } else if om_p > 0 || om_u > 0 {
        resultado = "omitido";
    }
    api_common::escribir_log(&[format!(
        "[{marca}] WU-CACHE | {} | {nombre} | {ruta} | {liberado} bytes | {borrados} archivos | {om_p} omitidos por permisos | {om_u} en uso",
        resultado.to_uppercase()
    )]);

    json!({
        "nombre": nombre, "ruta": ruta, "liberado_bytes": liberado,
        "archivos_borrados": borrados, "omitidos_permisos": om_p,
        "omitidos_en_uso": om_u, "resultado": resultado,
        "servicio": SERVICIO_WU, "rc_stop": rc_stop, "rc_start": rc_start,
    })
}

/// Limpia un ítem de la allowlist SEGURO (ya validado por /api/clean).
/// Devuelve {"nombre", "ruta", "liberado_bytes", "archivos_borrados",
/// "omitidos_permisos", "omitidos_en_uso", "resultado"}; los archivos
/// críticos de Windows se omiten siempre.
fn limpiar_item(it: &Value) -> Value {
    let nombre = it["nombre"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("?");
    let tipo = it["tipo"].as_str().unwrap_or("directorio");
    let ruta = it["ruta"].as_str().unwrap_or("");
    let critico = it
        .get("no_borrar")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || ARCHIVOS_NO_BORRAR.contains(&basename(ruta).to_lowercase().as_str());

    if critico {
        return json!({
            "nombre": nombre, "ruta": ruta, "liberado_bytes": 0,
            "archivos_borrados": 0, "omitidos_permisos": 0, "omitidos_en_uso": 0,
            "resultado": "omitido", "motivo": "archivo de sistema (no borrar)",
        });
    }

    // Caché de Windows Update: flujo especial con el servicio detenido.
    if es_cache_windows_update(ruta) {
        return limpiar_cache_wu(it);
    }

    if tipo == "papelera" {
        let ok = vaciar_papelera();
        return json!({
            "nombre": nombre, "ruta": ruta,
            "liberado_bytes": if ok { it["bytes"].as_u64().unwrap_or(0) } else { 0 },
            "archivos_borrados": 0, "omitidos_permisos": 0, "omitidos_en_uso": 0,
            "resultado": if ok { "eliminado" } else { "error" },
        });
    }

    if tipo == "archivo" && Path::new(ruta).is_file() {
        // Archivo individual (p. ej. un archivo grande de CUIDADO): se borra a secas.
        let tam = tamano_archivo(ruta);
        return match std::fs::remove_file(ruta_larga(ruta)) {
            Ok(()) => json!({
                "nombre": nombre, "ruta": ruta, "liberado_bytes": tam,
                "archivos_borrados": 1, "omitidos_permisos": 0, "omitidos_en_uso": 0,
                "resultado": "eliminado",
            }),
            Err(e) => {
                let en_uso = en_uso(&e);
                json!({
                    "nombre": nombre, "ruta": ruta, "liberado_bytes": 0,
                    "archivos_borrados": 0,
                    "omitidos_permisos": if en_uso { 0 } else { 1 },
                    "omitidos_en_uso": if en_uso { 1 } else { 0 },
                    "resultado": "omitido",
                })
            }
        };
    } else if tipo == "pycache" && Path::new(ruta).is_dir() {
        // Carpeta __pycache__: se borra completa (Python la regenera sola).
        let (liberado, mut borrados, mut om_p, om_u) = vaciar_contenido(ruta);
        if Path::new(ruta).is_dir() {
            match std::fs::remove_dir(ruta_larga(ruta)) {
                Ok(()) => borrados += 1,
                Err(_) => om_p += 1,
            }
        }
        let resultado = if liberado > 0 || borrados > 0 {
            "eliminado"
        } else if om_p > 0 || om_u > 0 {
            "omitido"
        } else {
            "error"
        };
        return json!({
            "nombre": nombre, "ruta": ruta, "liberado_bytes": liberado,
            "archivos_borrados": borrados, "omitidos_permisos": om_p,
            "omitidos_en_uso": om_u, "resultado": resultado,
        });
    } else if !Path::new(ruta).is_dir() {
        return json!({
            "nombre": nombre, "ruta": ruta, "liberado_bytes": 0,
            "archivos_borrados": 0, "omitidos_permisos": 1, "omitidos_en_uso": 0,
            "resultado": "error", "motivo": "ruta no encontrada",
        });
    }

    let (liberado, borrados, om_p, om_u) = vaciar_contenido(ruta);
    let resultado = if liberado > 0 || borrados > 0 {
        "eliminado"
    } else if om_p > 0 || om_u > 0 {
        "omitido"
    } else {
        "error"
    };
    json!({
        "nombre": nombre, "ruta": ruta, "liberado_bytes": liberado,
        "archivos_borrados": borrados, "omitidos_permisos": om_p,
        "omitidos_en_uso": om_u, "resultado": resultado,
    })
}

// ---------------------------------------------------------------------------
// Auditor de modelos IA (core/auditor_ia.py) — SOLO LECTURA, nunca borra
// ---------------------------------------------------------------------------

/// `stem` de un nombre: sin la última extensión.
fn stem(nombre: &str) -> &str {
    match nombre.rfind('.') {
        Some(i) if i > 0 => &nombre[..i],
        _ => nombre,
    }
}

/// `(base, num, total)` si el nombre termina en «-NNNNN-of-MMMMM»
/// (`_RE_SHARD` = `-(\d+)-of-(\d+)$` sobre el stem); si no, None.
fn parsear_shard(nombre: &str) -> Option<(String, u32, u32)> {
    let s = stem(nombre);
    let idx = s.rfind("-of-")?;
    let total_s = &s[idx + 4..];
    if total_s.is_empty() || !total_s.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let antes = &s[..idx];
    let idx2 = antes.rfind('-')?;
    let num_s = &antes[idx2 + 1..];
    if num_s.is_empty() || !num_s.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let total: u32 = total_s.parse().ok()?;
    let num: u32 = num_s.parse().ok()?;
    Some((antes[..idx2].to_string(), num, total))
}

/// Token de cuantización/variante: `^(?:iq|q|fp|bf|f)\d[\w]*$` (sin
/// mayúsculas). «qwen4» NO coincide («wen» no es dígito).
fn es_token_cuant(tok: &str) -> bool {
    let t = tok.to_lowercase();
    ["iq", "q", "fp", "bf", "f"].iter().any(|p| {
        t.strip_prefix(p).is_some_and(|r| {
            r.starts_with(|c: char| c.is_ascii_digit())
                && r.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
    })
}

/// Tokenización `[-. ]+` de un nombre (sin tokens vacíos).
fn tokenizar(s: &str) -> Vec<&str> {
    s.split(['-', '.', ' ']).filter(|t| !t.is_empty()).collect()
}

/// Prefijo base del modelo: quita el sufijo de shard y los tokens finales de
/// cuantización (`_base_modelo`).
fn base_modelo(nombre: &str) -> String {
    let s = match parsear_shard(nombre) {
        Some((base, _, _)) => base,
        None => stem(nombre).to_string(),
    };
    let mut tokens: Vec<&str> = tokenizar(&s);
    while tokens.len() > 1 && es_token_cuant(tokens[tokens.len() - 1]) {
        tokens.pop();
    }
    tokens.join("-")
}

/// Token de cuantización final del nombre (p. ej. «Q4_K_XL» en mayúsculas),
/// o "" si no lleva sufijo (`_variante_cuantizacion`).
fn variante_cuantizacion(nombre: &str) -> String {
    let s = match parsear_shard(nombre) {
        Some((base, _, _)) => base,
        None => stem(nombre).to_string(),
    };
    let tokens = tokenizar(&s);
    match tokens.last() {
        Some(&t) if es_token_cuant(t) => t.to_uppercase(),
        _ => String::new(),
    }
}

/// True si la ruta cuelga de una carpeta de modelos conocida (`_es_carpeta_modelo`).
fn es_carpeta_modelo(ruta: &str) -> bool {
    let rl = normcase(ruta);
    MARCAS_CARPETA_MODELO
        .iter()
        .any(|m| rl.contains(&format!("\\{m}")) || rl.starts_with(&format!("{m}\\")))
}

/// Rutas conocidas de modelos IA (`_carpetas_conocidas`).
fn carpetas_conocidas() -> Vec<String> {
    let hogar = std::env::var("USERPROFILE").unwrap_or_else(|_| "~".to_string());
    let mut rutas = Vec::new();
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        if !local.is_empty() {
            rutas.push(format!("{local}\\Strata"));
        }
    }
    rutas.push(format!("{hogar}\\.cache\\huggingface"));
    rutas.push(format!("{hogar}\\.lmstudio\\models"));
    rutas.push(format!("{hogar}\\.ollama\\models"));
    rutas
}

/// [(ruta, bytes)] de archivos MODELO/incompletos bajo `raiz` (sin seguir
/// enlaces, con tope MAX_ARCHIVOS_IA; `_escanear_carpeta_ia`).
fn escanear_carpeta_ia(raiz: &str) -> Vec<(String, u64)> {
    let mut encontrados = Vec::new();
    if raiz.is_empty() || !Path::new(raiz).is_dir() {
        return encontrados;
    }
    let mut pila = vec![raiz.to_string()];
    while let Some(carpeta) = pila.pop() {
        let es_raiz_strata = basename(&carpeta).to_lowercase() == "strata";
        let Ok(lectura) = std::fs::read_dir(&carpeta) else {
            continue;
        };
        let entradas: Vec<_> = lectura.flatten().collect();
        for entry in entradas {
            if encontrados.len() >= MAX_ARCHIVOS_IA {
                return encontrados;
            }
            let path = entry.path();
            let path_s = path.to_string_lossy().to_string();
            if es_enlace(&path_s) {
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(&path_s) else {
                continue;
            };
            if meta.is_dir() {
                let nombre = entry.file_name().to_string_lossy().to_lowercase();
                if !(es_raiz_strata && CARPETAS_RUNTIME_IA.contains(&nombre.as_str())) {
                    pila.push(path_s);
                }
                continue;
            }
            let ext = extension(&entry.file_name().to_string_lossy());
            if !EXT_MODELO.contains(&ext.as_str()) && !EXT_INCOMPLETA.contains(&ext.as_str()) {
                continue; // ajeno a modelos (.py/.dll/...): no cuenta
            }
            encontrados.push((path_s, meta.len()));
        }
    }
    encontrados
}

/// [(ruta, bytes)] de archivos modelo/incompletos del último escaneo completo
/// persistido (dstforge_last_scan.json). Nunca lanza: una caché corrupta
/// simplemente no aporta candidatos (`_candidatos_ultimo_escaneo`; en la
/// forma Rust de `grandes` los ítems son objetos {bytes, ruta}).
fn candidatos_ultimo_escaneo() -> Vec<(String, u64)> {
    let Ok(texto) = std::fs::read_to_string(config::ruta_ultimo_escaneo()) else {
        return Vec::new();
    };
    let Ok(datos) = serde_json::from_str::<Value>(&texto) else {
        return Vec::new();
    };
    let Some(grandes) = datos
        .get("datos")
        .and_then(|d| d.get("grandes"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut salida = Vec::new();
    for item in grandes {
        let ruta = item.get("ruta").and_then(Value::as_str).unwrap_or("");
        let tam = item.get("bytes").and_then(Value::as_u64).unwrap_or(0);
        let ext = extension(ruta);
        if EXT_MODELO.contains(&ext.as_str()) || EXT_INCOMPLETA.contains(&ext.as_str()) {
            salida.push((ruta.to_string(), tam));
        }
    }
    salida
}

/// Descargas incompletas (`_detectar_incompletos`): .part/.incomplete siempre
/// y .tmp solo en carpetas de modelos o > umbral. Ordenado por bytes desc.
fn detectar_incompletos(archivos: &[(String, u64)], umbral_tmp: u64) -> Vec<Value> {
    let mut salida: Vec<Value> = Vec::new();
    for (ruta, tam) in archivos {
        let ext = extension(ruta);
        if !EXT_INCOMPLETA.contains(&ext.as_str()) {
            continue;
        }
        let en_modelo = es_carpeta_modelo(ruta);
        if ext == ".tmp" && !en_modelo && tam < &umbral_tmp {
            continue; // .tmp ajeno a modelos y pequeño: ruido
        }
        let motivo = if ext == ".tmp" {
            if en_modelo {
                "volcado .tmp en carpeta de modelos"
            } else {
                "volcado .tmp grande (> umbral)"
            }
            .to_string()
        } else {
            format!("descarga incompleta ({})", ext.trim_start_matches('.'))
        };
        salida.push(json!({
            "nombre": basename(ruta), "ruta": ruta, "bytes": tam, "motivo": motivo,
        }));
    }
    salida.sort_by(|a, b| {
        b["bytes"]
            .as_u64()
            .unwrap_or(0)
            .cmp(&a["bytes"].as_u64().unwrap_or(0))
    });
    salida
}

#[derive(Default)]
struct GrupoShard {
    modelo: String,
    carpeta: String,
    total: u32,
    partes: std::collections::BTreeMap<u32, String>,
    bytes: u64,
}

/// Grupos «-NNNNN-of-MMMMM» incompletos en la misma carpeta
/// (`_detectar_shards_huerfanos`); los grupos completos NO se marcan.
fn detectar_shards_huerfanos(archivos: &[(String, u64)]) -> Vec<Value> {
    // clave: (normcase(carpeta), base.lower(), total)
    let mut grupos: std::collections::BTreeMap<(String, String, u32), GrupoShard> =
        std::collections::BTreeMap::new();
    for (ruta, tam) in archivos {
        let Some((base, num, total)) = parsear_shard(&basename(ruta)) else {
            continue;
        };
        if total < 2 || num < 1 || num > total {
            continue;
        }
        let carpeta = dirname(ruta);
        let clave = (normcase(&carpeta), base.to_lowercase(), total);
        let g = grupos.entry(clave).or_insert_with(|| GrupoShard {
            modelo: base.clone(),
            carpeta: carpeta.clone(),
            total,
            ..Default::default()
        });
        g.partes.insert(num, ruta.clone());
        g.bytes += tam;
    }
    let mut huerfanos = Vec::new();
    for g in grupos.values() {
        let faltan: Vec<u32> = (1..=g.total)
            .filter(|n| !g.partes.contains_key(n))
            .collect();
        if faltan.is_empty() {
            continue; // grupo completo: no es huérfano
        }
        let presentes: Vec<u32> = g.partes.keys().copied().collect();
        let archivos_: Vec<Value> = presentes
            .iter()
            .map(|n| json!(g.partes.get(n).cloned().unwrap_or_default()))
            .collect();
        huerfanos.push(json!({
            "modelo": g.modelo, "carpeta": g.carpeta, "total_partes": g.total,
            "partes_presentes": presentes, "faltan": faltan,
            "bytes": g.bytes, "archivos": archivos_,
        }));
    }
    huerfanos.sort_by(|a, b| {
        b["bytes"]
            .as_u64()
            .unwrap_or(0)
            .cmp(&a["bytes"].as_u64().unwrap_or(0))
    });
    huerfanos
}

#[derive(Default)]
struct GrupoCuant {
    modelo: String,
    variantes: std::collections::BTreeMap<String, Vec<String>>,
    bytes: u64,
    archivos: Vec<Value>,
}

/// Grupos con 2+ variantes de cuantización del mismo modelo base
/// (`_detectar_cuantizaciones_multiples`); los shards de UNA misma
/// cuantización cuentan como una sola variante.
fn detectar_cuantizaciones_multiples(archivos: &[(String, u64)]) -> Vec<Value> {
    let mut grupos: std::collections::BTreeMap<String, GrupoCuant> =
        std::collections::BTreeMap::new();
    for (ruta, tam) in archivos {
        let nombre = basename(ruta);
        if !EXT_MODELO.contains(&extension(&nombre).as_str()) {
            continue;
        }
        let base = base_modelo(&nombre);
        if base.is_empty() {
            continue;
        }
        let g = grupos
            .entry(base.to_lowercase())
            .or_insert_with(|| GrupoCuant {
                modelo: base.clone(),
                ..Default::default()
            });
        g.variantes
            .entry(variante_cuantizacion(&nombre))
            .or_default()
            .push(ruta.clone());
        g.bytes += tam;
        g.archivos.push(json!({ "ruta": ruta, "bytes": tam }));
    }
    let mut multiples = Vec::new();
    for g in grupos.values() {
        if g.variantes.len() < 2 {
            continue;
        }
        let variantes: Vec<Value> = g
            .variantes
            .keys()
            .map(|v| {
                json!(if v.is_empty() {
                    "(sin sufijo)".to_string()
                } else {
                    v.clone()
                })
            })
            .collect();
        multiples.push(json!({
            "modelo": g.modelo, "variantes": variantes,
            "bytes": g.bytes, "archivos": g.archivos,
        }));
    }
    multiples.sort_by(|a, b| {
        b["bytes"]
            .as_u64()
            .unwrap_or(0)
            .cmp(&a["bytes"].as_u64().unwrap_or(0))
    });
    multiples
}

/// Inventario y hallazgos del auditor IA (solo lectura; `auditar_modelos`).
/// {incompletos, shards_huerfanos, cuantizaciones_multiples, total_modelos,
/// tamano_total, archivos, carpetas, segundos}.
pub fn auditar_modelos() -> Value {
    let t0 = std::time::Instant::now();
    let mut archivos: std::collections::BTreeMap<String, (String, u64)> =
        std::collections::BTreeMap::new();
    let carpetas = carpetas_conocidas();
    for raiz in &carpetas {
        for (ruta, tam) in escanear_carpeta_ia(raiz) {
            archivos.entry(normcase(&ruta)).or_insert((ruta, tam));
        }
    }
    // Último escaneo completo (si existe): añade candidatos aún no vistos.
    for (ruta, tam) in candidatos_ultimo_escaneo() {
        let clave = normcase(&ruta);
        if !archivos.contains_key(&clave) && Path::new(&ruta).is_file() {
            archivos.insert(clave, (ruta, tam));
        }
    }
    let lista: Vec<(String, u64)> = archivos.into_values().collect();

    // Ruido: .tmp pequeños ajenos a carpetas de modelos y archivos sin
    // extensión de modelo/incompleta: NO cuentan en el inventario.
    let ruido: HashSet<String> = lista
        .iter()
        .filter(|(ruta, tam)| {
            let ext = extension(ruta);
            (!EXT_MODELO.contains(&ext.as_str()) && !EXT_INCOMPLETA.contains(&ext.as_str()))
                || (ext == ".tmp" && !es_carpeta_modelo(ruta) && tam < &UMBRAL_TMP_MODELO)
        })
        .map(|(ruta, _)| normcase(ruta))
        .collect();
    let inventario: Vec<&(String, u64)> = lista
        .iter()
        .filter(|(ruta, _)| !ruido.contains(&normcase(ruta)))
        .collect();

    let incompletos = detectar_incompletos(&lista, UMBRAL_TMP_MODELO);
    let shards = detectar_shards_huerfanos(&lista);
    let cuantis = detectar_cuantizaciones_multiples(&lista);

    let mut modelos: HashSet<String> = HashSet::new();
    for (ruta, _) in &inventario {
        let ext = extension(ruta);
        if EXT_MODELO.contains(&ext.as_str()) {
            modelos.insert(base_modelo(&basename(ruta)).to_lowercase());
        } else if EXT_INCOMPLETA.contains(&ext.as_str()) {
            // Descargas asociadas a modelos (p. ej. «modelo-Q4_K_M.gguf.part»).
            let nombre_base = basename(ruta);
            let s = stem(&nombre_base);
            modelos.insert(base_modelo(s).to_lowercase());
        }
    }
    let tamano_total: u64 = inventario.iter().map(|(_, t)| *t).sum();
    let carpetas_existentes: Vec<Value> = carpetas
        .iter()
        .filter(|c| Path::new(c.as_str()).is_dir())
        .map(|c| json!(c))
        .collect();
    json!({
        "incompletos": incompletos,
        "shards_huerfanos": shards,
        "cuantizaciones_multiples": cuantis,
        "total_modelos": modelos.len(),
        "tamano_total": tamano_total,
        "archivos": inventario.len(),
        "carpetas": carpetas_existentes,
        "segundos": (t0.elapsed().as_secs_f64() * 10.0).round() / 10.0,
    })
}

// ---------------------------------------------------------------------------
// Restos tras desinstalar (core/almacenamiento.py: buscar_restos)
// ---------------------------------------------------------------------------

/// Sufijo aceptado al emparejar por prefijo (`_RESTOS_SUFIJO` =
/// `(?:[0-9][0-9a-z]*|[0-9]*x64|[0-9]*x86|setup|installer)`). El sufijo ya
/// llega normalizado (solo [a-z0-9], minúsculas).
fn sufijo_resto_valido(suf: &str) -> bool {
    if suf.is_empty() {
        return false;
    }
    // [0-9][0-9a-z]*: empieza por dígito (el resto ya es [a-z0-9]).
    if suf.starts_with(|c: char| c.is_ascii_digit()) {
        return true;
    }
    // [0-9]*x64 / [0-9]*x86: dígitos precediendo el literal.
    for lit in ["x64", "x86"] {
        if let Some(pre) = suf.strip_suffix(lit) {
            if pre.chars().all(|c| c.is_ascii_digit()) {
                return true;
            }
        }
    }
    // setup | installer (coincidencia exacta).
    suf == "setup" || suf == "installer"
}

/// Raíces donde buscar restos (`_roots_restos`): APPDATA, LOCALAPPDATA,
/// PROGRAMDATA + %LOCALAPPDATA%\Programs.
fn roots_restos() -> Vec<String> {
    let mut roots = Vec::new();
    for var in ["APPDATA", "LOCALAPPDATA", "PROGRAMDATA"] {
        if let Ok(base) = std::env::var(var) {
            if !base.is_empty() && Path::new(&base).is_dir() {
                roots.push(base);
            }
        }
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        if !local.is_empty() {
            let programs = format!("{local}\\Programs");
            if Path::new(&programs).is_dir() {
                roots.push(programs);
            }
        }
    }
    roots
}

/// Busca restos de la app `nombre` en AppData/ProgramData (`buscar_restos`):
/// umbral estricto (coincidencia exacta o prefijo + sufijo corto de
/// versión/arquitectura). Err si el nombre normalizado es demasiado corto.
/// `editor` solo se conserva para mostrarlo (no participa en el emparejado).
pub fn buscar_restos(nombre: &str, editor: &str) -> Result<Vec<Value>, String> {
    let _ = editor;
    let nombre_norm = api_common::norm(nombre);
    if nombre_norm.chars().count() < 3 {
        return Err("Nombre de aplicación demasiado corto (mínimo 3 caracteres)".to_string());
    }
    let estricto = nombre_norm.chars().count() >= 4;
    let mut encontrados = Vec::new();
    let mut vistos: HashSet<String> = HashSet::new();
    for root in roots_restos() {
        let Ok(lectura) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in lectura.flatten() {
            let path = entry.path();
            let path_s = path.to_string_lossy().to_string();
            if es_enlace(&path_s) {
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(&path_s) else {
                continue;
            };
            if !meta.is_dir() {
                continue;
            }
            let entry_name = entry.file_name().to_string_lossy().to_string();
            let fn_norm = api_common::norm(&entry_name);
            if fn_norm.is_empty() || RESTOS_EXCLUIR.contains(&fn_norm.as_str()) {
                continue;
            }
            let clave = normcase(&path_s);
            if vistos.contains(&clave) {
                continue;
            }
            let mut coincide = fn_norm == nombre_norm;
            if !coincide && estricto {
                if let Some(resto) = fn_norm.strip_prefix(&nombre_norm) {
                    if resto.chars().count() <= 20 && sufijo_resto_valido(resto) {
                        coincide = true;
                    }
                }
            }
            if !coincide {
                continue;
            }
            vistos.insert(clave);
            let (tam, n) = medir_carpeta_segura(&path_s);
            encontrados.push(json!({
                "ruta": path_s, "bytes": tam, "archivos": n, "nombre": entry_name,
            }));
        }
    }
    encontrados.sort_by(|a, b| {
        b["bytes"]
            .as_u64()
            .unwrap_or(0)
            .cmp(&a["bytes"].as_u64().unwrap_or(0))
            .then_with(|| {
                a["ruta"]
                    .as_str()
                    .unwrap_or("")
                    .to_lowercase()
                    .cmp(&b["ruta"].as_str().unwrap_or("").to_lowercase())
            })
    });
    Ok(encontrados)
}

// ---------------------------------------------------------------------------
// Validación y auditoría de envíos a la Papelera (almacenamiento.py)
// ---------------------------------------------------------------------------

/// Valida una lista de rutas para enviarlas a la Papelera
/// (`_validar_rutas_papelera`): rechaza lista vacía, >500 rutas y rutas
/// críticas/inexistentes. Err("motivo") si NO queda ninguna ruta válida.
pub(crate) fn validar_rutas_papelera(rutas: &Value) -> Result<(Vec<String>, Vec<Value>), String> {
    let Some(lista) = rutas.as_array() else {
        return Err("Falta la lista de rutas a enviar a la Papelera".to_string());
    };
    if lista.is_empty() {
        return Err("Falta la lista de rutas a enviar a la Papelera".to_string());
    }
    if lista.len() > 500 {
        return Err("Máximo 500 rutas por envío".to_string());
    }
    let mut validas = Vec::new();
    let mut invalidas = Vec::new();
    for r in lista {
        let rs = r.as_str().unwrap_or("").trim().to_string();
        if rs.is_empty() {
            continue;
        }
        let abso = abspath(&rs);
        if !api_common::ruta_papelera_permitida(&abso) {
            invalidas.push(json!({ "ruta": rs, "motivo": "ruta crítica del sistema" }));
        } else if !Path::new(&abso).exists() {
            invalidas.push(json!({ "ruta": rs, "motivo": "no existe" }));
        } else {
            validas.push(abso);
        }
    }
    if validas.is_empty() {
        return Err("Ninguna de las rutas es válida para enviarse a la Papelera".to_string());
    }
    Ok((validas, invalidas))
}

/// Escribe la auditoría de un envío a la papelera en dstforge_log.txt
/// (`_auditar_papelera`).
pub(crate) fn auditar_papelera(
    marca: &str,
    origen: &str,
    validas: &[String],
    movidas: usize,
    invalidas: &[Value],
    ok: bool,
) {
    let mut lineas = vec![format!("=== {origen} {marca} — enviar a la papelera ===")];
    for r in validas {
        lineas.push(format!("[{marca}] PAPELERA | {origen} | {r}"));
    }
    for inv in invalidas {
        let motivo = inv.get("motivo").and_then(Value::as_str).unwrap_or("");
        let ruta = inv.get("ruta").and_then(Value::as_str).unwrap_or("");
        lineas.push(format!(
            "[{marca}] PAPELERA | rechazada ({motivo}) | {ruta}"
        ));
    }
    lineas.push(format!(
        "[{marca}] PAPELERA | resultado: {} | {movidas} enviada(s) a la Papelera (recuperables)",
        if ok { "OK" } else { "FALLO" }
    ));
    api_common::escribir_log(&lineas);
}

// ---------------------------------------------------------------------------
// Handlers HTTP (limpieza.py)
// ---------------------------------------------------------------------------

/// Representación de un valor JSON como la haría `repr()` de Python (para los
/// mensajes de error «Índice no válido: …»).
fn repr_python(v: &Value) -> String {
    match v {
        Value::String(s) => format!("'{}'", s.replace('\'', "\\'")),
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        other => other.to_string(),
    }
}

/// Bytes de un resumen (helper interno del log de /api/clean).
fn liberado_de(r: &Value) -> u64 {
    r.get("liberado_bytes").and_then(Value::as_u64).unwrap_or(0)
}

/// `POST /api/clean` `{scan_id, indices?|rutas?}`: borrado estricto de la
/// allowlist del último escaneo. Errores: 403 sin escaneo/scan_id obsoleto,
/// 400 índice inválido/fuera de la allowlist, 403 ruta fuera de la allowlist.
pub async fn api_clean(
    State(estado): State<Arc<EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(respuesta) = crate::server::seguridad_post(&estado, &headers) {
        return respuesta;
    }
    let cuerpo = api_common::cuerpo_json(&body);
    let scan_id = cuerpo
        .get("scan_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let Some((activo, items)) = api_common::leer_seguro() else {
        return api_common::json_error(403, "No hay ningún escaneo completado con cachés SEGURO");
    };
    if scan_id != activo {
        return api_common::json_error(403, "scan_id obsoleto o desconocido; vuelve a escanear");
    }

    // Selección de ítems: por índice, por ruta EXACTA o VACIAR sin admin.
    let seleccion: Vec<Value> = if let Some(indices) =
        cuerpo.get("indices").and_then(Value::as_array)
    {
        let mut sel = Vec::new();
        for i in indices {
            let Some(n) = i.as_i64() else {
                return api_common::json_error(
                    400,
                    &format!("Índice no válido: {}", repr_python(i)),
                );
            };
            if n < 0 || n as usize >= items.len() {
                return api_common::json_error(400, &format!("Índice fuera de la allowlist: {n}"));
            }
            sel.push(items[n as usize].clone());
        }
        sel
    } else if let Some(pedidas) = cuerpo.get("rutas").and_then(Value::as_array) {
        let permitidas: HashSet<String> = items
            .iter()
            .filter_map(|it| it.get("ruta").and_then(Value::as_str))
            .filter(|r| !r.is_empty())
            .map(clave_ruta)
            .collect();
        let mut pedidas_norm: HashSet<String> = HashSet::new();
        for r in pedidas {
            let r_str = r
                .as_str()
                .map(String::from)
                .unwrap_or_else(|| r.to_string());
            let clave = clave_ruta(&r_str);
            if !permitidas.contains(&clave) {
                return api_common::json_error(
                    403,
                    &format!("Ruta fuera de la allowlist: {r_str}"),
                );
            }
            pedidas_norm.insert(clave);
        }
        items
            .iter()
            .filter(|it| {
                let ruta = it.get("ruta").and_then(Value::as_str).unwrap_or("");
                pedidas_norm.contains(&clave_ruta(ruta))
            })
            .cloned()
            .collect()
    } else {
        // Sin selección explícita: solo ítems SEGURO sin privilegios extra.
        items
            .iter()
            .filter(|it| {
                it.get("nivel").and_then(Value::as_str) == Some("VACIAR")
                    && !it
                        .get("requiere_admin")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
            })
            .cloned()
            .collect()
    };

    // Ejecución del borrado (bloqueante: disco + servicio wuauserv).
    let marca = api_common::marca_local();
    let admin = config::es_admin();
    let privilegio = if admin { "ADMIN" } else { "usuario estándar" };
    let resumenes = match bloqueante(move || {
        let mut resumenes = Vec::new();
        for it in &seleccion {
            resumenes.push(limpiar_item(it));
        }
        resumenes
    })
    .await
    {
        Ok(r) => r,
        Err(e) => return api_common::json_error(500, &e),
    };

    // Log de auditoría: cabecera + una línea por ítem + total.
    let mut lineas = vec![format!(
        "=== Limpieza {marca} (REAL) — {} ítem(s) — {privilegio} ===",
        resumenes.len()
    )];
    let mut liberado_total = 0u64;
    let mut om_permisos_total = 0u64;
    let mut om_en_uso_total = 0u64;
    let mut archivos_total = 0u64;
    for r in &resumenes {
        liberado_total += r.get("liberado_bytes").and_then(Value::as_u64).unwrap_or(0);
        om_permisos_total += r
            .get("omitidos_permisos")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        om_en_uso_total += r
            .get("omitidos_en_uso")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        archivos_total += r
            .get("archivos_borrados")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let resultado = r
            .get("resultado")
            .and_then(Value::as_str)
            .unwrap_or("?")
            .to_uppercase();
        let ruta = r
            .get("ruta")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("(Papelera)");
        let nombre = r.get("nombre").and_then(Value::as_str).unwrap_or("?");
        let mut linea = format!(
            "[{marca}] {resultado:9} | {:>10} | {ruta} | {nombre}",
            api_common::fmt_bytes(liberado_de(r) as f64)
        );
        if let Some(motivo) = r.get("motivo").and_then(Value::as_str) {
            linea.push_str(&format!(" | {motivo}"));
        }
        lineas.push(linea);
    }
    lineas.push(format!(
        "--- Total: {} liberados, {} archivos borrados, {} omitidos por permisos, {} omitidos por estar en uso ---",
        api_common::fmt_bytes(liberado_total as f64),
        archivos_total,
        om_permisos_total,
        om_en_uso_total
    ));
    api_common::escribir_log(&lineas);

    api_common::json_resp(json!({
        "ok": true,
        "dry_run": false,
        "liberado_bytes": liberado_total,
        "archivos_borrados": archivos_total,
        "omitidos_permisos": om_permisos_total,
        "omitidos_en_uso": om_en_uso_total,
        "bloqueados": om_permisos_total + om_en_uso_total,
        "resumen": resumenes,
    }))
}

/// `GET /api/limpieza/auditor_ia`: auditor informativo de modelos IA
/// (.gguf/.safetensors). NO borra nada; el envío a la Papelera es
/// POST /api/limpieza/papelera_archivo.
pub async fn api_auditor_ia() -> Response {
    match bloqueante(auditar_modelos).await {
        Ok(hallazgos) => {
            let mut salida = hallazgos;
            if let Some(obj) = salida.as_object_mut() {
                obj.insert("ok".to_string(), json!(true));
            }
            api_common::json_resp(salida)
        }
        Err(e) => api_common::json_error(500, &e),
    }
}

/// `GET /api/limpieza/instaladores_olvidados`: inventario de .exe/.msi con
/// >30 días en Descargas (solo lectura; el envío es a la Papelera).
pub async fn api_instaladores_olvidados() -> Response {
    match bloqueante(|| listar_instaladores_olvidados(30, None)).await {
        Ok(items) => {
            let total_bytes: u64 = items
                .iter()
                .map(|i| i.get("bytes").and_then(Value::as_u64).unwrap_or(0))
                .sum();
            api_common::json_resp(json!({
                "ok": true,
                "items": items,
                "total": items.len(),
                "total_bytes": total_bytes,
            }))
        }
        Err(e) => api_common::json_error(500, &e),
    }
}

/// `POST /api/limpieza/papelera_archivo` `{rutas}`: envío seguro a la
/// Papelera de archivos concretos (p. ej. hallazgos del auditor IA).
pub async fn api_papelera_archivo(
    State(estado): State<Arc<EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(respuesta) = crate::server::seguridad_post(&estado, &headers) {
        return respuesta;
    }
    let cuerpo = api_common::cuerpo_json(&body);
    let (validas, invalidas) =
        match validar_rutas_papelera(cuerpo.get("rutas").unwrap_or(&Value::Null)) {
            Ok(v) => v,
            Err(motivo) => return api_common::json_error(400, &motivo),
        };
    let marca = api_common::marca_local();
    let validas_c = validas.clone();
    let (liberado, ok, movidas) = match bloqueante(move || {
        let mut liberado = 0u64;
        for r in &validas_c {
            liberado += tamano_archivo(r);
        }
        let (ok, movidas) = api_common::enviar_a_papelera(&validas_c);
        (liberado, ok, movidas)
    })
    .await
    {
        Ok(t) => t,
        Err(e) => return api_common::json_error(500, &e),
    };
    auditar_papelera(&marca, "Auditor IA", &validas, movidas, &invalidas, ok);
    api_common::json_resp(json!({
        "ok": ok,
        "movidas": movidas,
        "invalidas": invalidas,
        "liberado_bytes": if ok { liberado } else { 0 },
        "error": if ok {
            Value::Null
        } else {
            json!("SHFileOperationW falló o la operación se abortó")
        },
        "simulado": false,
    }))
}

/// Deshace de un solo clic todo lo que DSTForge ha tocado (v1.6.0
/// `_deshacer_todo_dstforge`):
///
///   1) restaura los tweaks respaldados a su estado original exacto
///      (dstforge_tweaks_backup.json) con `ajustes::restaurar_todo()`;
///   2) rehabilita las entradas de inicio que DSTForge deshabilitó
///      (dstforge_startup_backup.json) una a una, con su origen exacto;
///   3) restaura el estado previo de las tareas del Programador
///      (dstforge_tareas_backup.json) con `tareas::restaurar_tareas_respaldadas()`
///      (reutiliza `cambiar_estado_tarea`; sin archivo => nada que hacer).
///
/// Nunca lanza; devuelve el resumen `{"ok", "dry_run", ...}` para el
/// endpoint HTTP (DSTForge-RS no tiene modo simulación: `dry_run: false`).
fn deshacer_todo_dstforge() -> Value {
    let marca = api_common::marca_local();

    // 1) Tweaks respaldados (conteo desde el propio JSON de respaldo).
    let n_tweaks = std::fs::read_to_string(config::ruta_respaldos_tweaks())
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .map(|v| {
            if v.is_object() {
                v.as_object().map(|o| o.len()).unwrap_or(0)
            } else {
                0
            }
        })
        .unwrap_or(0);

    // 2) Entradas de inicio deshabilitadas por DSTForge.
    let entradas_inicio = crate::sistema::leer_respaldo_inicio();

    let mut errores: Vec<String> = Vec::new();
    // 2a) Tweaks: valores originales exactos (los que no existían, se eliminan).
    if n_tweaks > 0 {
        let (ok_tweaks, mensaje_tweaks) = crate::ajustes::restaurar_todo();
        if !ok_tweaks {
            errores.push(format!("tweaks: {mensaje_tweaks}"));
        }
    }
    // 2b) Inicio: cada entrada respaldada se rehabilita con su origen exacto.
    let mut habilitados = 0usize;
    for e in &entradas_inicio {
        let id_entrada = e.get("id").and_then(Value::as_str).unwrap_or("");
        let nombre = e.get("nombre").and_then(Value::as_str).unwrap_or("");
        let origen = e.get("origen").and_then(Value::as_str).unwrap_or("");
        let (ok_e, detalle_e) =
            crate::sistema::toggle_inicio("habilitar", id_entrada, nombre, "", origen);
        if ok_e {
            habilitados += 1;
        } else {
            let muestra = if nombre.is_empty() { "?" } else { nombre };
            errores.push(format!("inicio «{muestra}»: {detalle_e}"));
        }
    }

    // 2c) Tareas del Programador: estado previo de cada entrada respaldada.
    //     `restaurar_tareas_respaldadas` nunca paniquea (respaldo ausente =>
    //     (0, 0, [])) y acumula errores por entrada sin abortar el resto.
    let (n_tareas, tareas_restauradas, errores_tareas) =
        crate::tareas::restaurar_tareas_respaldadas();
    errores.extend(errores_tareas);

    let mut partes: Vec<String> = Vec::new();
    if n_tweaks > 0 {
        partes.push(format!("{n_tweaks} ajuste(s) restaurados"));
    }
    if !entradas_inicio.is_empty() {
        partes.push(format!(
            "{habilitados} de {} entrada(s) de inicio rehabilitadas",
            entradas_inicio.len()
        ));
    }
    if n_tareas > 0 {
        partes.push(format!(
            "{tareas_restauradas} de {n_tareas} tarea(s) restauradas"
        ));
    }
    let mut mensaje = if partes.is_empty() {
        "DSTForge no tiene cambios respaldados que deshacer".to_string()
    } else {
        partes.join("; ")
    };
    if !errores.is_empty() {
        let junta: String = errores.join("; ").chars().take(300).collect();
        mensaje = format!("{mensaje} — incidencias: {junta}");
    }
    let mut linea = format!(
        "[{marca}] DESHECHO | tweaks={n_tweaks} | inicio_habilitados={}/{} | tareas_restauradas={}/{}",
        habilitados,
        entradas_inicio.len(),
        tareas_restauradas,
        n_tareas
    );
    if !errores.is_empty() {
        let junta: String = errores.join("; ").chars().take(300).collect();
        linea.push_str(&format!(" | {junta}"));
    }
    api_common::escribir_log(&[format!("=== DSTForge {marca} — Deshacer todo ==="), linea]);
    json!({
        "ok": errores.is_empty(),
        "dry_run": false,
        "tweaks_respaldados": n_tweaks,
        "inicio_respaldados": entradas_inicio.len(),
        "inicio_habilitados": habilitados,
        // Clave coherente con «tareas_restauradas» (la anterior,
        // «tareas_respaldados», no la leía el proyecto ni app.js).
        "tareas_respaldadas": n_tareas,
        "tareas_restauradas": tareas_restauradas,
        "errores": errores.iter().take(20).collect::<Vec<_>>(),
        "mensaje": mensaje,
    })
}

/// `POST /api/datos/deshacer_todo`: deshace todo lo que DSTForge ha tocado
/// (tweaks respaldados + entradas de inicio deshabilitadas). El CSRF ya lo
/// validó `seguridad_post`; sin cambios respaldados -> ok:true con mensaje
/// neutro. 200 si todo fue bien; 500 con `error` si hubo incidencias.
pub async fn api_deshacer_todo(
    State(estado): State<Arc<EstadoServidor>>,
    headers: HeaderMap,
    _body: String,
) -> Response {
    if let Some(respuesta) = crate::server::seguridad_post(&estado, &headers) {
        return respuesta;
    }
    let mut cuerpo = match bloqueante(deshacer_todo_dstforge).await {
        Ok(r) => r,
        Err(e) => return api_common::json_error(500, &e),
    };
    let ok = cuerpo.get("ok").and_then(Value::as_bool).unwrap_or(false);
    let mensaje = if ok {
        String::new()
    } else {
        cuerpo
            .get("mensaje")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    if let Some(obj) = cuerpo.as_object_mut() {
        obj.insert("ok".into(), json!(ok));
        if !ok {
            let error = if mensaje.is_empty() {
                "La deshacer global terminó con incidencias"
            } else {
                mensaje.as_str()
            };
            obj.insert("error".into(), json!(error));
        }
    }
    api_common::json_resp_codigo(if ok { 200 } else { 500 }, cuerpo)
}

/// `POST /api/open_location` `{path}`: abre/selecciona la ruta en el
/// Explorador (validación estricta: local X:\..., sin comillas, existente).
pub async fn api_open_location(
    State(estado): State<Arc<EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(respuesta) = crate::server::seguridad_post(&estado, &headers) {
        return respuesta;
    }
    let cuerpo = api_common::cuerpo_json(&body);
    let carpeta = cuerpo
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if carpeta.is_empty() {
        return api_common::json_error(400, "Falta la ruta");
    }
    // Validación estricta: ruta local X:\... (sin UNC): ^[A-Za-z]:[\\/]
    let bytes = carpeta.as_bytes();
    let local = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/');
    if !local {
        return api_common::json_error(403, "Ruta no local (se requiere formato X:\\...)");
    }
    if carpeta.contains('"') {
        return api_common::json_error(403, "La ruta no debe contener comillas \"");
    }
    let carpeta = normaliza_separadores(&abspath(&carpeta));
    if !Path::new(&carpeta).exists() {
        return api_common::json_error(404, &format!("No existe: {carpeta}"));
    }
    // Cadena directa (sin shell) para tolerar espacios con seguridad.
    match bloqueante(move || api_common::seleccionar_en_explorador(&carpeta)).await {
        Ok(Ok(())) => api_common::json_resp(json!({ "ok": true })),
        Ok(Err(e)) => api_common::json_error(500, &e),
        Err(e) => api_common::json_error(500, &e),
    }
}

/// `POST /api/copy_clipboard` `{texto}`: copia con la API NATIVA del
/// portapapeles (nunca un subprocess con consola).
pub async fn api_copy_clipboard(
    State(estado): State<Arc<EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(respuesta) = crate::server::seguridad_post(&estado, &headers) {
        return respuesta;
    }
    let cuerpo = api_common::cuerpo_json(&body);
    let texto = cuerpo
        .get("texto")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if api_common::copiar_portapapeles(&texto) {
        api_common::json_resp(json!({ "ok": true }))
    } else {
        api_common::json_error(500, "No se pudo acceder al portapapeles")
    }
}

/// `POST /api/datos/abrir_carpeta`: abre la carpeta de datos activa en el
/// Explorador de Windows (lista de argumentos, sin shell).
pub async fn api_datos_abrir_carpeta(
    State(estado): State<Arc<EstadoServidor>>,
    headers: HeaderMap,
) -> Response {
    if let Some(respuesta) = crate::server::seguridad_post(&estado, &headers) {
        return respuesta;
    }
    let directorio = config::directorio_datos();
    let _ = std::fs::create_dir_all(&directorio); // el Explorador informará si falla
    let ruta = directorio.to_string_lossy().to_string();
    let ruta_abrir = ruta.clone();
    match bloqueante(move || api_common::abrir_carpeta_explorador(&ruta_abrir)).await {
        Ok(Ok(())) => api_common::json_resp(json!({ "ok": true, "ruta": ruta })),
        Ok(Err(e)) => api_common::json_error(500, &e),
        Err(e) => api_common::json_error(500, &e),
    }
}

/// `POST /api/apps/restos` `{nombre, editor?}`: restos tras desinstalar con
/// umbral estricto en AppData/ProgramData.
pub async fn api_apps_restos(
    State(estado): State<Arc<EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(respuesta) = crate::server::seguridad_post(&estado, &headers) {
        return respuesta;
    }
    let cuerpo = api_common::cuerpo_json(&body);
    let nombre = cuerpo
        .get("nombre")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let editor = cuerpo
        .get("editor")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if nombre.is_empty() {
        return api_common::json_error(400, "Falta el nombre de la aplicación");
    }
    if nombre.chars().count() > 200 || nombre.contains('"') {
        return api_common::json_error(400, "Nombre de aplicación no válido");
    }
    let nombre_b = nombre.clone();
    match bloqueante(move || buscar_restos(&nombre_b, &editor)).await {
        Ok(Ok(restos)) => api_common::json_resp(json!({
            "ok": true, "nombre": nombre, "restos": restos,
        })),
        Ok(Err(motivo)) => api_common::json_error(400, &motivo),
        Err(e) => api_common::json_error(500, &e),
    }
}
// ---------------------------------------------------------------------------
// Pruebas unitarias (v2.0.x — cachés de shaders GPU, punto 5)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod pruebas_caches_gpu {
    use super::*;

    #[test]
    fn rutas_caches_gpu_catalogo_cerrado() {
        let local = r"C:\Users\ana\AppData\Local";
        let caches = caches_gpu_shaders(local);
        let rutas: Vec<&str> = caches.iter().map(|(_, r)| r.as_str()).collect();
        // Las rutas obligatorias del punto 5 están todas y bajo %LOCALAPPDATA%.
        for esperada in [
            r"C:\Users\ana\AppData\Local\D3DSCache",
            r"C:\Users\ana\AppData\Local\AMD\DxCache",
            r"C:\Users\ana\AppData\Local\AMD\GLCache",
            r"C:\Users\ana\AppData\Local\NVIDIA\DXCache",
            r"C:\Users\ana\AppData\Local\NVIDIA\GLCache",
            r"C:\Users\ana\AppData\Local\NVIDIA\NV_Cache",
            r"C:\Users\ana\AppData\Local\NVIDIA Corporation\NV_Cache",
        ] {
            assert!(rutas.contains(&esperada), "falta la caché {esperada}");
        }
        // Whitelist: NINGUNA ruta fuera de %LOCALAPPDATA% (nunca System32,
        // ProgramData ni el directorio del usuario directamente).
        for r in &rutas {
            assert!(
                r.starts_with(&format!("{local}\\")),
                "ruta fuera de LOCALAPPDATA: {r}"
            );
            assert!(!r.to_lowercase().contains("system32"));
        }
    }

    #[test]
    fn subcategoria_gpu_para_caches_shaders() {
        let local = r"C:\Users\ana\AppData\Local";
        for (nombre, ruta) in caches_gpu_shaders(local) {
            assert_eq!(
                subcategoria_de("directorio", nombre, &ruta),
                "gpu",
                "{nombre} debe clasificar como gpu"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Pruebas unitarias v2.2 lote 9 — opt-in, subcategoría gaming y VDF de Steam
// ---------------------------------------------------------------------------

#[cfg(test)]
mod pruebas_lote9_optin_gaming {
    use super::*;

    #[test]
    fn subcategoria_gaming_para_commonredist_y_desarrollo_para_cargo() {
        // _CommonRedist (gaming) — antes de «sistema».
        assert_eq!(
            subcategoria_de(
                "directorio",
                "Redistribuibles de Steam (_CommonRedist)",
                r"D:\SteamLibrary\steamapps\common\Steamworks Shared\_CommonRedist"
            ),
            "gaming"
        );
        // Caché de Cargo (desarrollo, marca «cargo»).
        assert_eq!(
            subcategoria_de(
                "directorio",
                "Caché de Cargo",
                r"C:\Users\ana\.cargo\registry\cache"
            ),
            "desarrollo"
        );
        // Las clasificaciones anteriores NO cambian.
        assert_eq!(
            subcategoria_de("papelera", "Papelera de reciclaje", ""),
            "sistema"
        );
        assert_eq!(
            subcategoria_de(
                "directorio",
                "Caché de Chrome (Default\\Cache)",
                r"C:\Users\ana\AppData\Local\Google\Chrome\User Data\Default\Cache"
            ),
            "navegadores"
        );
    }

    #[test]
    fn opt_in_solo_gpu_desarrollo_y_gaming() {
        assert!(es_opt_in("gpu"));
        assert!(es_opt_in("desarrollo"));
        assert!(es_opt_in("gaming"));
        assert!(!es_opt_in("sistema"));
        assert!(!es_opt_in("navegadores"));
    }

    #[test]
    fn parsear_libraryfolders_vdf_extrae_rutas_declaradas() {
        // VDF típico de Steam: la instalación principal y una biblioteca
        // adicional (con separadores mixtos / y \).
        let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\Program Files (x86)\\Steam\"\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"D:/SteamLibrary\"\n\t}\n}\n";
        let rutas = parsear_libraryfolders_vdf(vdf);
        assert_eq!(rutas.len(), 2, "debe extraer las dos rutas: {rutas:?}");
        assert_eq!(rutas[0], "C:\\Program Files (x86)\\Steam");
        assert_eq!(rutas[1], "D:\\SteamLibrary", "los '/' se normalizan a '\\'");

        // Texto vacío / sin clave "path" / clave sin valor: nunca lanza.
        assert!(parsear_libraryfolders_vdf("").is_empty());
        assert!(parsear_libraryfolders_vdf("\"label\"\t\t\"Juegos\"\n").is_empty());
        assert!(parsear_libraryfolders_vdf("\"path\"\t\t\"\" \n").is_empty());
        assert!(parsear_libraryfolders_vdf("\"path\"").is_empty());
    }

    #[test]
    fn commonredist_rutas_siempre_subcarpeta_cerrada() {
        // Solo lectura del disco real: cualquier ruta devuelta debe ser la
        // subcarpeta CERRADA _CommonRedist (jamás steamapps\common\<juego>).
        for (nombre, ruta) in rutas_steam_commonredist() {
            let rl = ruta.to_lowercase();
            assert!(
                rl.ends_with("\\steamapps\\common\\steamworks shared\\_commonredist"),
                "ruta fuera de la subcarpeta cerrada: {ruta}"
            );
            assert!(
                rl.contains("steamworks shared"),
                "falta Steamworks Shared: {ruta}"
            );
            assert!(!nombre.is_empty());
        }
    }

    #[test]
    fn letra_unidad_solo_letras() {
        assert_eq!(letra_unidad(r"D:\SteamLibrary"), "D");
        assert_eq!(letra_unidad(r"e:\juegos"), "E");
        assert_eq!(letra_unidad("\\\\servidor\\recurso"), "?");
        assert_eq!(letra_unidad(""), "?");
    }
}

// ---------------------------------------------------------------------------
// Pruebas unitarias de seguridad de rutas y borrado (v2.0.x — cobertura)
// ---------------------------------------------------------------------------
//
// Trabajan EXCLUSIVAMENTE sobre directorios creados bajo `std::env::temp_dir()`
// y se limpian al final (guard `Drop`, también si un assert paniquea). NUNCA
// tocan carpetas reales del usuario: no vacían la papelera, no borran rutas
// del sistema y no lanzan el Explorador (solo se prueban ramas de rechazo).

#[cfg(test)]
mod pruebas_seguridad_rutas {
    use super::*;

    /// Crea (si no existe) un directorio temporal aislado para la prueba.
    fn dir_temp(nombre: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dstforge_pruebas_{}", nombre));
        std::fs::create_dir_all(&dir).expect("no se pudo crear el directorio temporal");
        dir
    }

    /// Elimina el directorio temporal al salir de la prueba (aunque panique).
    struct LimpiaTmp(PathBuf);
    impl Drop for LimpiaTmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    // --- 1) RESTOS_EXCLUIR protege las apps propias y el sistema -----------

    #[test]
    fn restos_excluir_protege_dstforge_windows_microsoft() {
        for esperada in ["dstforge", "windows", "microsoft"] {
            assert!(
                RESTOS_EXCLUIR.contains(&esperada),
                "RESTOS_EXCLUIR debe proteger «{esperada}»"
            );
        }
        // Las exclusiones clásicas de almacenamiento siguen intactas.
        for otra in [
            "packages",
            "packagecache",
            "modifiedwindowsapps",
            "temp",
            "tmp",
        ] {
            assert!(
                RESTOS_EXCLUIR.contains(&otra),
                "falta la exclusión «{otra}»"
            );
        }
    }

    // --- 2) Validación de rutas de la Papelera (papelera_archivo) -----------

    #[test]
    fn papelera_rechaza_lista_vacia_y_cuerpo_invalido() {
        // Lista vacía / cuerpo que no es array / solo rutas vacías: Err.
        assert!(
            validar_rutas_papelera(&serde_json::json!([])).is_err(),
            "lista vacía"
        );
        assert!(
            validar_rutas_papelera(&serde_json::Value::Null).is_err(),
            "cuerpo no-array"
        );
        assert!(
            validar_rutas_papelera(&serde_json::json!(["", "   "])).is_err(),
            "solo rutas vacías o en blanco"
        );
    }

    #[test]
    fn papelera_rechaza_raiz_de_unidad_y_rutas_criticas() {
        // Raíz de unidad y carpetas críticas: ruta_papelera_permitida las veta.
        for critica in [
            "C:\\",
            "C:\\Windows",
            "C:\\Windows\\System32",
            "C:\\Program Files",
        ] {
            assert!(
                !crate::api_common::ruta_papelera_permitida(critica),
                "«{critica}» debe estar bloqueada para la papelera"
            );
        }
        // validar_rutas_papelera también las rechaza (todas inválidas => Err).
        let err = validar_rutas_papelera(&serde_json::json!(["C:\\"])).unwrap_err();
        assert!(!err.is_empty());
        let err = validar_rutas_papelera(&serde_json::json!(["C:\\Windows"])).unwrap_err();
        assert!(!err.is_empty());
    }

    #[test]
    fn papelera_rechaza_path_traversal_y_rutas_unc() {
        // Traversal que aterriza en una carpeta crítica: rechazado.
        let traversal = "C:\\Windows\\System32\\..\\..\\..\\Windows\\System32";
        assert!(
            validar_rutas_papelera(&serde_json::json!([traversal])).is_err(),
            "el path traversal hacia C:\\Windows debe rechazarse"
        );
        // Rutas UNC \\servidor\recurso: nunca son rutas locales válidas.
        for unc in ["\\\\servidor\\recurso", "\\\\10.0.0.1\\compartido\\algo"] {
            assert!(
                !crate::api_common::ruta_papelera_permitida(unc),
                "la ruta UNC «{unc}» debe bloquearse"
            );
            assert!(
                validar_rutas_papelera(&serde_json::json!([unc])).is_err(),
                "la ruta UNC «{unc}» debe rechazarse"
            );
        }
    }

    #[test]
    fn papelera_rechaza_archivos_inexistentes_y_separa_validas() {
        let dir = dir_temp("papelera_validacion");
        let _limpieza = LimpiaTmp(dir.clone());

        // Archivo inexistente bajo el temp: motivo «no existe», nunca válido.
        let fantasma = dir.join("no_existe_prueba.bin");
        let err =
            validar_rutas_papelera(&serde_json::json!([fantasma.to_string_lossy()])).unwrap_err();
        assert!(err.contains("válida"), "mensaje esperado: {err}");

        // Mixta: la existente pasa la validación; la inválida se reporta.
        // (validar_rutas_papelera NO mueve nada: solo valida.)
        let real = dir.join("real.txt");
        std::fs::write(&real, b"datos").unwrap();
        let (validas, invalidas) = validar_rutas_papelera(&serde_json::json!([
            real.to_string_lossy(),
            fantasma.to_string_lossy(),
        ]))
        .expect("la ruta temporal existente debe ser válida");
        assert_eq!(validas.len(), 1, "solo la existente debe pasar");
        assert_eq!(
            invalidas.len(),
            1,
            "la inexistente debe listarse como inválida"
        );
        assert_eq!(invalidas[0]["motivo"], "no existe");
        // El archivo real sigue intacto tras validar.
        assert!(real.exists());
    }

    // --- 3) Rechazo de IDs/categorías fuera de allowlist --------------------

    #[test]
    fn buscar_restos_rechaza_nombres_cortos_o_vacios() {
        // Nombre vacío o <3 caracteres: Err ANTES de tocar disco.
        for malo in ["", "  ", "a", "ab"] {
            let err = buscar_restos(malo, "").unwrap_err();
            assert!(
                err.contains("corto") || err.contains("caracteres"),
                "mensaje: {err}"
            );
        }
    }

    // --- 4) Cálculos de tamaño y enumeración seguros ------------------------

    #[test]
    fn tamano_archivo_cero_si_no_existe() {
        let dir = dir_temp("tamano_inexistente");
        let _limpieza = LimpiaTmp(dir.clone());
        let fantasma = dir.join("fantasma.bin");
        assert_eq!(tamano_archivo(&fantasma.to_string_lossy()), 0);
        // Cadena vacía tampoco lanza.
        assert_eq!(tamano_archivo(""), 0);
    }

    #[test]
    fn medicion_carpeta_vacia_y_unicode_segura() {
        let dir = dir_temp("medicion_unicode");
        let _limpieza = LimpiaTmp(dir.clone());

        // Directorio temporal vacío: (0, 0) sin panic.
        assert_eq!(medir_carpeta(&dir.to_string_lossy()), (0, 0));
        assert_eq!(medir_carpeta_segura(&dir.to_string_lossy()), (0, 0));

        // Nombres Unicode (acentos, CJK, emoji) + subcarpeta anidada.
        let sub = dir.join("ñandú_中文_emoji🚀");
        std::fs::create_dir_all(sub.join("anidada")).unwrap();
        std::fs::write(sub.join("archivo_ñandi.txt"), vec![7u8; 123]).unwrap();
        std::fs::write(sub.join("anidada\\中文🚀.dat"), vec![9u8; 45]).unwrap();

        let (tam, n) = medir_carpeta_segura(&dir.to_string_lossy());
        assert_eq!(tam, 123 + 45, "suma exacta de bytes");
        assert_eq!(n, 2, "conteo exacto de archivos");
        // La medición no segura coincide en un árbol sin enlaces.
        assert_eq!(medir_carpeta(&dir.to_string_lossy()), (tam, n));

        // tamano_archivo sobre el archivo Unicode.
        assert_eq!(
            tamano_archivo(&sub.join("archivo_ñandi.txt").to_string_lossy()),
            123
        );
    }

    #[test]
    fn enumeracion_subdirectorios_con_patrones_y_exclusiones() {
        let dir = dir_temp("enumeracion_subdirs");
        let _limpieza = LimpiaTmp(dir.clone());

        std::fs::create_dir_all(dir.join("Default")).unwrap();
        std::fs::create_dir_all(dir.join("Profile 1")).unwrap();
        std::fs::create_dir_all(dir.join("Otro")).unwrap();
        std::fs::write(dir.join(" suelto.txt"), b"x").unwrap();

        // «default» y «profile *» emparejan sin mayúsculas; los archivos no.
        let encontrados = subdirectorios_de(&dir.to_string_lossy(), &["default", "profile *"]);
        let nombres: Vec<String> = encontrados
            .iter()
            .map(|r| basename(r).to_lowercase())
            .collect();
        assert!(
            nombres.contains(&"default".to_string()),
            "falta Default: {nombres:?}"
        );
        assert!(
            nombres.contains(&"profile 1".to_string()),
            "falta Profile 1: {nombres:?}"
        );
        assert!(
            !nombres.contains(&"otro".to_string()),
            "«Otro» no debe emparejar"
        );

        // Padre inexistente: [] sin panic.
        let fantasma = dir.join("no_existe");
        assert!(subdirectorios_de(&fantasma.to_string_lossy(), &["*"]).is_empty());
    }

    #[test]
    fn detectar_pycache_respeta_exclusiones_y_profundidad() {
        let dir = dir_temp("pycache_exclusiones");
        let _limpieza = LimpiaTmp(dir.clone());

        // __pycache__ legítimo con contenido > 0 B: se detecta.
        let py = dir.join("proyecto\\__pycache__");
        std::fs::create_dir_all(&py).unwrap();
        std::fs::write(py.join("modulo.cpython-312.pyc"), vec![1u8; 64]).unwrap();

        // Excluido por nombre (windows): NO se detecta.
        let excluida = dir.join("windows\\__pycache__");
        std::fs::create_dir_all(&excluida).unwrap();
        std::fs::write(excluida.join("x.pyc"), vec![2u8; 32]).unwrap();

        let encontrados = detectar_pycache(&dir.to_string_lossy());
        assert_eq!(
            encontrados.len(),
            1,
            "solo el __pycache__ legítimo: {encontrados:?}"
        );
        assert_eq!(encontrados[0]["bytes"], 64);
        assert_eq!(encontrados[0]["archivos"], 1);

        // __pycache__ vacío (0 B): no aporta candidatos.
        let vacio = dir.join("vacio\\__pycache__");
        std::fs::create_dir_all(&vacio).unwrap();
        let encontrados = detectar_pycache(&dir.to_string_lossy());
        assert_eq!(encontrados.len(), 1, "el __pycache__ vacío no cuenta");

        // Perfil vacío/inexistente: [] sin panic.
        assert!(detectar_pycache("").is_empty());
        let fantasma = dir.join("no_existe");
        assert!(detectar_pycache(&fantasma.to_string_lossy()).is_empty());
    }

    // --- 5) limpiar_item: críticos y rutas inexistentes sin tocar disco -----

    #[test]
    fn limpiar_item_omite_criticos_y_rutas_inexistentes() {
        // Archivo crítico de Windows (pagefile.sys): omitido SIN borrar.
        let critico = limpiar_item(&serde_json::json!({
            "nombre": "pagefile.sys", "ruta": "C:\\pagefile.sys",
            "tipo": "archivo", "bytes": 0,
        }));
        assert_eq!(critico["resultado"], "omitido");
        assert_eq!(critico["liberado_bytes"], 0);
        assert_eq!(critico["archivos_borrados"], 0);

        // Flag no_borrar explícito: omitido aunque la ruta sea temporal.
        let dir = dir_temp("limpiar_no_borrar");
        let _limpieza = LimpiaTmp(dir.clone());
        let temporal = dir.join("conservar.txt");
        std::fs::write(&temporal, b"importante").unwrap();
        let omitido = limpiar_item(&serde_json::json!({
            "nombre": "conservar", "ruta": temporal.to_string_lossy(),
            "tipo": "archivo", "no_borrar": true,
        }));
        assert_eq!(omitido["resultado"], "omitido");
        assert!(temporal.exists(), "un ítem no_borrar NO debe tocarse");

        // Ruta inexistente (directorio): error «ruta no encontrada», sin panic.
        let fantasma = dir.join("no_existe");
        let resultado = limpiar_item(&serde_json::json!({
            "nombre": "fantasma", "ruta": fantasma.to_string_lossy(), "tipo": "directorio",
        }));
        assert_eq!(resultado["resultado"], "error");
        assert_eq!(resultado["motivo"], "ruta no encontrada");
    }

    // --- 6) open_location: rechazos de ruta (sin abrir el Explorador) -------

    /// Construye un EstadoServidor de prueba y cabeceras CSRF válidas para
    /// invocar el handler directamente (las rutas rechazadas retornan ANTES
    /// de cualquier efecto, así que nunca se lanza el Explorador).
    fn estado_y_cabeceras_validas(
        token: &str,
        puerto: u16,
    ) -> (
        std::sync::Arc<crate::server::EstadoServidor>,
        axum::http::HeaderMap,
    ) {
        let estado = std::sync::Arc::new(crate::server::EstadoServidor {
            token: token.to_string(),
            puerto,
            escaneo: std::sync::Arc::new(crate::scan::EstadoEscaneo::default()),
        });
        let mut headers = axum::http::HeaderMap::new();
        headers.insert("x-session-token", token.parse().unwrap());
        headers.insert(
            axum::http::header::HOST,
            format!("127.0.0.1:{puerto}").parse().unwrap(),
        );
        headers.insert(
            axum::http::header::CONTENT_TYPE,
            "application/json".parse().unwrap(),
        );
        (estado, headers)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn open_location_rechaza_rutas_no_validas() {
        use axum::extract::State;

        // Gate CSRF primero: token inválido => 403 (nunca llega a la ruta).
        let (estado, _) = estado_y_cabeceras_validas("token-ok", 49321);
        let mut headers_malos = axum::http::HeaderMap::new();
        headers_malos.insert("x-session-token", "token-malo".parse().unwrap());
        headers_malos.insert(axum::http::header::HOST, "127.0.0.1:49321".parse().unwrap());
        headers_malos.insert(
            axum::http::header::CONTENT_TYPE,
            "application/json".parse().unwrap(),
        );
        let resp = api_open_location(
            State(estado),
            headers_malos,
            r#"{"path":"C:\\Windows"}"#.to_string(),
        )
        .await;
        assert_eq!(resp.status(), axum::http::StatusCode::FORBIDDEN);

        // Con headers válidos, las rutas peligrosas se rechazan sin efecto:
        // ruta vacía (400), UNC (403), comillas (403), inexistente (404).
        let casos = [
            (r#"{"path":""}"#, 400u16),
            (r#"{"path":"\\\\servidor\\recurso"}"#, 403),
            (r#"{"path":"C:\\algo\"con\"comillas"}"#, 403),
            (r#"{"path":"C:\\dstforge_no_existe_xyz_987"}"#, 404),
        ];
        for (cuerpo, esperado) in casos {
            let (estado, headers) = estado_y_cabeceras_validas("token-ok", 49321);
            let resp = api_open_location(State(estado), headers, cuerpo.to_string()).await;
            assert_eq!(
                resp.status().as_u16(),
                esperado,
                "cuerpo {cuerpo} debe dar {}",
                esperado
            );
        }
    }
}
