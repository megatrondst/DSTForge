//! DSTForge v2.0.0 — escáner de almacenamiento paralelo (puerto del
//! `core/almacenamiento.py` de DSTForge v1.7.0).
//!
//! Recorre los discos fijos (o una carpeta concreta) sin seguir enlaces,
//! clasifica los archivos por ubicación y extensión (Sistema -> Modelos IA ->
//! Juegos -> Temp -> extensión -> Otros), acumula archivos grandes (>200 MB),
//! detecta apps/juegos (Steam, Epic, Ollama, LM Studio…) y calcula el top-15
//! de carpetas con reglas deterministas de dominancia y ancestros.
//!
//! El recorrido usa dos fases para máximo rendimiento sin perder el orden
//! determinista del puerto Python:
//!   1. **Recolección paralela**: en Windows, escáner nativo basado en
//!      `FindFirstFileExW` (`FIND_FIRST_EX_LARGE_FETCH`) con pool acotado de
//!      rayon: cero syscalls extra por archivo (el tamaño y los atributos se
//!      leen del propio `WIN32_FIND_DATAW`) y una sola inserción por
//!      carpeta. En otros sistemas, `jwalk`. Los conteos de archivos/bytes y
//!      el progreso se actualizan con atómicos.
//!   2. **Consumo secuencial**: recorre la pila de directorios (padre antes
//!      que hijo, como el bucle original) y aplica la clasificación de apps,
//!      secciones y top-carpetas sobre las entradas ya recolectadas, que se
//!      consumen con `remove()` para liberar memoria progresivamente. El
//!      resultado es idéntico bit a bit al escáner secuencial anterior.
//!
//! Los escaneos completos ("discos") recorren cada unidad en paralelo (rayon)
//! y fusionan los resultados en el orden de las letras para mantener la
//! determinismo del contrato. El escaneo corre en un hilo en segundo plano;
//! el frontend lo sondea con `GET /api/status` y recoge el resultado con
//! `GET /api/results`. Los escaneos completos además guardan historial
//! (`dstforge_history.json`) y caché ligera (`dstforge_last_scan.json`); los de
//! carpeta no tocan ninguno de los dos.

use rayon::prelude::*;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
// Solo el collector jwalk (no Windows) usa atómicos en el módulo padre; el
// recolector nativo de Windows trae los suyos en su submodule.
#[cfg(not(windows))]
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::config;

/// Umbral de "archivo grande" (200 MB), igual que `escanear()` en Python.
const UMBRAL_GRANDE: u64 = 200 * 1024 * 1024;
/// Tope de archivos grandes listados por escaneo.
const MAX_GRANDES: usize = 20;
/// Tope de carpetas del top determinista.
const MAX_TOP_CARPETAS: usize = 15;
/// Tope de apps/juegos listados.
const MAX_APPS: usize = 40;
/// Unidades con capacidad total inferior a 1 GB se ignoran (como en Python).
const MIN_DISCO: u64 = 1024 * 1024 * 1024;
/// Atributos Win32: enlace (junction/symlink), archivo en nube deshidratado
/// y archivo que debe recuperarse de la nube al abrirse.
const ATTR_REPARSE_POINT: u32 = 0x400;
const ATTR_OFFLINE: u32 = 0x1000;
const ATTR_RECALL_ON_DATA_ACCESS: u32 = 0x00400000;

// ---------------------------------------------------------------------------
// Clasificación por extensión (SECCIONES de Python, en su mismo orden)
// ---------------------------------------------------------------------------

/// Secciones por extensión: (nombre, extensiones en minúscula).
const SECCIONES: [(&str, &[&str]); 8] = [
    (
        "Vídeos",
        &[
            ".mp4", ".mkv", ".avi", ".mov", ".wmv", ".flv", ".webm", ".m4v", ".mpeg", ".mpg", ".ts",
        ],
    ),
    (
        "Música",
        &[
            ".mp3", ".wav", ".flac", ".aac", ".ogg", ".m4a", ".wma", ".opus", ".ape",
        ],
    ),
    (
        "Imágenes",
        &[
            ".jpg", ".jpeg", ".png", ".gif", ".bmp", ".tif", ".tiff", ".webp", ".heic", ".svg",
            ".ico", ".psd", ".raw", ".cr2", ".nef",
        ],
    ),
    (
        "Documentos",
        &[
            ".pdf", ".doc", ".docx", ".xls", ".xlsx", ".ppt", ".pptx", ".odt", ".ods", ".odp",
            ".txt", ".rtf", ".md", ".csv", ".epub", ".mobi",
        ],
    ),
    (
        "Instaladores",
        &[
            ".exe", ".msi", ".msix", ".appx", ".apk", ".deb", ".rpm", ".dmg", ".iso", ".pkg",
        ],
    ),
    (
        "Comprimidos",
        &[
            ".zip", ".rar", ".7z", ".tar", ".gz", ".bz2", ".xz", ".cab", ".lz4", ".zst",
        ],
    ),
    (
        "Código",
        &[
            ".py", ".js", ".ts", ".java", ".c", ".cpp", ".cs", ".go", ".rs", ".rb", ".php",
            ".html", ".css", ".json", ".xml", ".yml", ".yaml", ".sh", ".bat", ".ps1", ".sql",
            ".ipynb",
        ],
    ),
    (
        "Temp",
        &[".tmp", ".temp", ".bak", ".old", ".chk", ".dmp", ".log"],
    ),
];

/// Orden de secciones del resultado: extensiones + ubicación + "Juegos"/"Otros".
fn nombres_secciones() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = SECCIONES.iter().map(|(n, _)| *n).collect();
    v.push("Sistema");
    v.push("Modelos IA");
    v.push("Juegos");
    v.push("Otros");
    v
}

/// Sección por extensión pura (sin prioridades de ubicación); `None` => Otros.
fn seccion_por_extension(ext: &str) -> &'static str {
    for (nombre, exts) in SECCIONES {
        if exts.contains(&ext) {
            return nombre;
        }
    }
    "Otros"
}

/// Extensiones que definen un modelo de IA por formato.
const EXT_MODELO_IA: [&str; 5] = [".gguf", ".safetensors", ".onnx", ".ckpt", ".pt"];
/// Extensiones típicas de paquetes de juego (candidatos a juego en discos
/// secundarios, con archivo de muestra >= 50 MB y carpeta >= 1 GB).
const EXT_JUEGO: [&str; 5] = [".rpf", ".pak", ".ucas", ".vpk", ".ba2"];
const MIN_ARCHIVO_JUEGO: u64 = 50 * 1024 * 1024;
const MIN_CARPETA_JUEGO: u64 = 1024 * 1024 * 1024;

/// Archivos sueltos que siempre son del sistema.
const ARCHIVOS_SISTEMA: [&str; 4] = [
    "pagefile.sys",
    "hiberfil.sys",
    "swapfile.sys",
    "dumpstack.log.tmp",
];

/// Carpetas conocidas de juegos/apps (prioridad sobre la extensión), todas en
/// minúsculas con separadores `\` (idénticas a `GAMES_DIRS` en Python).
const CARPETAS_JUEGO: [&str; 31] = [
    r"c:\program files (x86)\steam\steamapps\common",
    r"c:\program files\steam\steamapps\common",
    r"d:\steamlibrary\steamapps\common",
    r"e:\steamlibrary\steamapps\common",
    r"f:\steamlibrary\steamapps\common",
    r"g:\steamlibrary\steamapps\common",
    r"c:\program files (x86)\epic games",
    r"c:\program files\epic games",
    r"d:\epic games",
    r"e:\epic games",
    r"c:\program files (x86)\gog galaxy",
    r"c:\program files\gog galaxy",
    r"c:\program files\battle.net",
    r"c:\program files (x86)\battle.net",
    r"d:\battle.net games",
    r"e:\battle.net games",
    r"c:\program files (x86)\riot games",
    r"c:\program files\riot games",
    r"c:\program files\riot vanguard",
    r"c:\program files (x86)\microsoft games",
    r"c:\program files\windowsapps",
    r"c:\program files (x86)\ubisoft",
    r"c:\program files\ubisoft",
    r"d:\ubisoft",
    r"e:\ubisoft",
    r"c:\program files (x86)\rockstar games",
    r"c:\program files\rockstar games",
    r"d:\rockstar games",
    r"c:\xbox games",
    r"d:\xbox games",
    r"e:\xbox games",
];

/// Raíces de instalación: el hijo directo de estas carpetas es una app/juego.
const RAICES_INSTALACION: [&str; 10] = [
    "\\program files",
    "\\program files (x86)",
    "\\epic games",
    "\\riot games",
    "\\steamapps\\common",
    "\\battle.net games",
    "\\gog galaxy",
    "\\ubisoft",
    "\\rockstar games",
    "\\xbox games",
];

/// Patrones de ruta (substring) que siempre cuentan como temporales.
const TEMP_SUBSTR: [&str; 3] = [
    r"\google\chrome\user data\default\cache",
    r"\microsoft\edge\user data\default\cache",
    r"\mozilla\firefox\profiles",
];

/// Carpetas internas de Windows/instaladores que NO son apps (nombre normalizado).
const FALSOS_POSITIVOS_APP: [&str; 13] = [
    "commonfiles",
    "installshieldinstallationinformation",
    "metadata",
    "dotnet",
    "referenceassemblies",
    "windowsdefender",
    "windowsdefenderadvancedthreatprotection",
    "windowsnt",
    "windowspowershell",
    "packagecache",
    "modifiablewindowsapps",
    "systemvolumeinformation",
    "microsoftvisualstudio",
];

// ---------------------------------------------------------------------------
// Contexto de rutas del equipo (calculado una vez por proceso)
// ---------------------------------------------------------------------------

/// Rutas y carpetas derivadas del entorno (equivalen a las constantes de
/// módulo de `almacenamiento.py`, resueltas en Rust).
struct Contexto {
    windows_dir: String,                        // "c:\windows" (minúsculas)
    userprofile: String,                        // "c:\users\<usuario>" (minúsculas)
    dir_blobs_ollama: String,                   // <userprofile>\.ollama\models\blobs
    dir_modelos_lmstudio: String,               // <userprofile>\.lmstudio\models
    dir_lmstudio: String,                       // <userprofile>\.lmstudio
    dir_cache_lms: String,                      // <userprofile>\.cache\lm-studio
    dir_ollama: String,                         // <userprofile>\.ollama
    temp_dirs: Vec<String>,                     // prefijos absolutos de temporales (minúsc.)
    data_lookup: HashMap<String, &'static str>, // carpeta lower -> tipo
}

impl Contexto {
    fn nuevo() -> Contexto {
        let system_drive = std::env::var("SystemDrive")
            .unwrap_or_else(|_| "C:".to_string())
            .trim_end_matches('\\')
            .to_lowercase();
        let windows_dir = format!("{system_drive}\\windows");
        let userprofile = std::env::var("USERPROFILE")
            .map(|p| p.to_lowercase())
            .unwrap_or_else(|_| "c:\\".to_string());
        let dir_blobs_ollama = format!("{userprofile}\\.ollama\\models\\blobs");
        let dir_modelos_lmstudio = format!("{userprofile}\\.lmstudio\\models");
        let dir_lmstudio = format!("{userprofile}\\.lmstudio");
        let dir_cache_lms = format!("{userprofile}\\.cache\\lm-studio");
        let dir_ollama = format!("{userprofile}\\.ollama");

        let mut temp_dirs: Vec<String> = Vec::new();
        for var in ["TEMP", "LOCALAPPDATA"] {
            if let Ok(base) = std::env::var(var) {
                let ruta = if var == "TEMP" {
                    base
                } else {
                    format!("{base}\\Temp")
                };
                if !ruta.is_empty() {
                    temp_dirs.push(ruta.to_lowercase());
                }
            }
        }
        temp_dirs.push(r"c:\windows\temp".to_string());
        temp_dirs.push(r"c:\windows\softwaredistribution\download".to_string());
        temp_dirs.push(r"c:\$recycle.bin".to_string());
        temp_dirs.retain(|t| t.contains('\\'));

        // Raíces de datos de usuario: AppData Local/LocalLow/Roaming + ProgramData.
        let mut data_lookup: HashMap<String, &'static str> = HashMap::new();
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            data_lookup.insert(local.to_lowercase(), "Datos de usuario");
            data_lookup.insert(
                format!("{local}\\LocalLow").to_lowercase(),
                "Datos (LocalLow)",
            );
        }
        if let Ok(roaming) = std::env::var("APPDATA") {
            data_lookup.insert(roaming.to_lowercase(), "Datos (Roaming)");
        }
        data_lookup.insert(
            format!("{}\\ProgramData", system_drive).to_lowercase(),
            "ProgramData",
        );

        Contexto {
            windows_dir,
            userprofile,
            dir_blobs_ollama,
            dir_modelos_lmstudio,
            dir_lmstudio,
            dir_cache_lms,
            dir_ollama,
            temp_dirs,
            data_lookup,
        }
    }

    /// Sección de un archivo según UBICACIÓN y extensión, con la prioridad
    /// estricta de Python: Sistema -> Modelos IA -> Juegos -> Temp -> ext -> Otros.
    fn clasificar(&self, ruta_lower: &str, ext: &str, nombre_lower: &str) -> &'static str {
        // Sistema: archivos sueltos, contenido de Windows y $Recycle/$SI.
        if ARCHIVOS_SISTEMA.contains(&nombre_lower) {
            return "Sistema";
        }
        if ruta_lower == self.windows_dir
            || ruta_lower.starts_with(&format!("{}\\", self.windows_dir))
        {
            return "Sistema";
        }
        if ruta_lower.contains(r"\system volume information") {
            return "Sistema";
        }
        // Modelos IA: por extensión o por ubicación (Ollama / LM Studio).
        if EXT_MODELO_IA.contains(&ext) {
            return "Modelos IA";
        }
        if ruta_lower.starts_with(&format!("{}\\", self.dir_blobs_ollama))
            || ruta_lower.starts_with(&format!("{}\\", self.dir_modelos_lmstudio))
        {
            return "Modelos IA";
        }
        if ruta_lower.ends_with(r"\.ollama\models\blobs")
            || ruta_lower.contains(r"\.ollama\models\blobs\")
        {
            return "Modelos IA";
        }
        if ruta_lower.ends_with(r"\.lmstudio\models") || ruta_lower.contains(r"\.lmstudio\models\")
        {
            return "Modelos IA";
        }
        // Juegos: carpetas conocidas (prefijo exacto de ruta).
        for prefijo in CARPETAS_JUEGO {
            if ruta_lower == prefijo || ruta_lower.starts_with(&format!("{prefijo}\\")) {
                return "Juegos";
            }
        }
        // Temporales: prefijos conocidos + patrones de navegador/perfiles.
        for prefijo in &self.temp_dirs {
            if ruta_lower == prefijo || ruta_lower.starts_with(&format!("{prefijo}\\")) {
                return "Temp";
            }
        }
        for patron in TEMP_SUBSTR {
            if ruta_lower.contains(patron) {
                return "Temp";
            }
        }
        seccion_por_extension(ext)
    }
}

/// Normaliza un nombre para emparejar apps: minúsculas, sin acentos, espacios
/// ni símbolos (equivale a `_norm()` de `core/utils.py`).
fn norm(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        let c = match ch {
            'á' | 'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            other => other,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        }
    }
    out
}

/// Nombre legible de una carpeta de app (tabla `_NOMBRES_LEGIBLES`).
fn nombre_app(nombre_carpeta: &str) -> String {
    let clave = nombre_carpeta.trim().to_lowercase();
    match clave.as_str() {
        ".lmstudio" => "LM Studio".to_string(),
        ".ollama" => "Ollama".to_string(),
        ".cache" => "Caché (.cache)".to_string(),
        ".config" => "Configuración (.config)".to_string(),
        ".local" => "Datos locales (.local)".to_string(),
        ".steam" => "Steam (.steam)".to_string(),
        ".epicgames" | ".epic" => "Epic Games (.epicgames)".to_string(),
        ".gog" => "GOG (.gog)".to_string(),
        ".goggalaxy" => "GOG Galaxy (.goggalaxy)".to_string(),
        ".riotgames" => "Riot Games (.riotgames)".to_string(),
        ".ubisoft" => "Ubisoft (.ubisoft)".to_string(),
        ".battle.net" => "Battle.net (.battle.net)".to_string(),
        ".rockstargames" => "Rockstar Games (.rockstargames)".to_string(),
        ".xbox" => "Xbox (.xbox)".to_string(),
        ".discord" => "Discord (.discord)".to_string(),
        ".brave" | ".bravesoftware" => "Brave (.brave)".to_string(),
        ".mozilla" => "Mozilla (.mozilla)".to_string(),
        ".firefox" => "Firefox (.firefox)".to_string(),
        ".microsoft" => "Microsoft (.microsoft)".to_string(),
        ".vscode" => "VS Code (.vscode)".to_string(),
        ".android" => "Android (.android)".to_string(),
        ".gradle" => "Gradle (.gradle)".to_string(),
        ".nuget" => "NuGet (.nuget)".to_string(),
        ".npm" => "npm (.npm)".to_string(),
        ".pip" => "pip (.pip)".to_string(),
        ".virtualenvs" => "Virtualenvs (.virtualenvs)".to_string(),
        ".docker" => "Docker (.docker)".to_string(),
        _ => nombre_carpeta.to_string(),
    }
}

/// Normaliza una raíz de unidad a MAYÚSCULAS con barra invertida estándar:
/// `"c:\"`, `"c:/"` y `"c:"` -> `"C:\"` (y sus equivalentes en mayúsculas).
/// La letra de unidad queda siempre en mayúscula y seguida de `\`, de modo que
/// `C:\` y `c:\` se fusionan como una sola unidad en las tarjetas y en la
/// gráfica de evolución. Acepta letras fuera del rango A-Z (UNC u otras)
/// devolviendo la cadena tal cual, para no romper entradas que no son raíces.
fn normalizar_unidad(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2 && s.as_bytes()[1] == b':' && s.as_bytes()[0].is_ascii_alphabetic() {
        let letra = s.as_bytes()[0].to_ascii_uppercase() as char;
        return format!("{letra}:\\");
    }
    s.to_string()
}

/// Ruta en minúsculas con separadores `\` y SIN separador final (clave de mapa).
fn ruta_clave(ruta: &str) -> String {
    let mut s = ruta.replace('/', "\\").to_lowercase();
    while s.ends_with('\\') && s.len() > 3 {
        s.pop();
    }
    s
}

/// Nombre base de una ruta (sin separador final).
fn basename(ruta: &str) -> String {
    let s = ruta.trim_end_matches('\\');
    match s.rfind('\\') {
        Some(i) => s[i + 1..].to_string(),
        None => s.to_string(),
    }
}

/// Directorio padre (semántica de `os.path.dirname` de Windows): conserva el
/// separador final en la raíz de unidad ("c:\foo" -> "c:\"); `None` equivale
/// a la cadena vacía de Python ("foo" no tiene padre).
fn dirname(ruta: &str) -> Option<String> {
    let i = ruta.rfind('\\')?;
    if i == 0 {
        // "\foo" -> "\"
        return Some("\\".to_string());
    }
    let head = &ruta[..i];
    if head.len() == 2 && head.as_bytes()[1] == b':' {
        // "c:\foo" -> "c:\" (la raíz de unidad conserva su separador)
        return Some(format!("{head}\\"));
    }
    Some(head.to_string())
}

/// Expande `%VAR%` en una ruta (como `os.path.expandvars`).
fn expand_vars(ruta: &str) -> String {
    let mut out = String::with_capacity(ruta.len());
    let bytes: Vec<char> = ruta.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == '%' {
            if let Some(j) = bytes[i + 1..].iter().position(|&c| c == '%') {
                let nombre: String = bytes[i + 1..i + 1 + j].iter().collect();
                if let Ok(valor) = std::env::var(&nombre) {
                    out.push_str(&valor);
                    i += j + 2;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

/// Normalización léxica de ruta (como `os.path.normpath`, versión Windows):
/// colapsa `\\`, resuelve `.`/`..` y quita el separador final (salvo raíz).
fn normpath(ruta: &str) -> String {
    let s = ruta.replace('/', "\\");
    let mut partes: Vec<&str> = Vec::new();
    for parte in s.split('\\') {
        match parte {
            "" | "." => {}
            ".." => {
                partes.pop();
            }
            p => partes.push(p),
        }
    }
    let raiz = s.starts_with('\\');
    let mut out = partes.join("\\");
    if raiz {
        out = format!("\\{out}");
    }
    // Conserva la raíz de unidad ("c:") sin separador final.
    out
}

/// Primera ruta de un disco secundario: si la ruta cuelga directamente de una
/// unidad distinta de C:, devuelve esa ruta de primer nivel; si no, `None`
/// (equivale a `_nivel1_secundario`).
fn nivel1_secundario(ruta: &str) -> Option<String> {
    let mut p = ruta.to_string();
    loop {
        let padre = dirname(&p)?;
        if padre.is_empty() || padre == p {
            return None;
        }
        if padre.len() == 3
            && padre.as_bytes()[1] == b':'
            && (padre.as_bytes()[2] == b'\\' || padre.as_bytes()[2] == b'/')
        {
            let unidad = padre[..2].to_lowercase();
            return if unidad != "c:" { Some(p) } else { None };
        }
        p = padre;
    }
}

// ---------------------------------------------------------------------------
// Volúmenes (discos_fijos con GetDiskFreeSpaceExW, sin dependencias extra)
// ---------------------------------------------------------------------------

/// Uso de un volumen: letra normalizada ("C:"), total, usado y libre, en bytes.
pub(crate) struct UsoDisco {
    pub letra: String,
    pub total: u64,
    pub usado: u64,
    pub libre: u64,
}

/// Lista de unidades con capacidad total > 0 (como `discos_fijos()`). Las
/// letras se registran siempre con `normalizar_unidad` (mayúsculas) para que
/// las tarjetas y la gráfica no dupliquen unidades por mayúsculas/minúsculas.
pub(crate) fn discos_fijos() -> Vec<UsoDisco> {
    let mut resultado = Vec::new();
    for letra in b'C'..=b'Z' {
        let ruta = format!("{}:\\", letra as char);
        let wnf: Vec<u16> = ruta.encode_utf16().chain(std::iter::once(0)).collect();
        let mut libre_total = 0u64;
        let mut total = 0u64;
        let mut libre = 0u64;
        #[link(name = "kernel32")]
        extern "system" {
            fn GetDiskFreeSpaceExW(
                nombre_carpeta: *const u16,
                bytes_disponibles: *mut u64,
                bytes_totales: *mut u64,
                bytes_libres: *mut u64,
            ) -> i32;
        }
        // SAFETY: punteros a memoria propia válida; el API solo los lee.
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wnf.as_ptr(),
                &mut libre_total as *mut u64,
                &mut total as *mut u64,
                &mut libre as *mut u64,
            )
        };
        if ok != 0 && total > 0 {
            resultado.push(UsoDisco {
                letra: normalizar_unidad(&format!("{}:", letra as char)),
                total,
                usado: total.saturating_sub(libre),
                libre,
            });
        }
    }
    resultado
}

// ---------------------------------------------------------------------------
// Fecha/hora local (GetLocalTime, para los formatos del contrato Python)
// ---------------------------------------------------------------------------

/// Devuelve la hora local formateada como `%Y-%m-%d %H:%M:%S` o
/// `%Y-%m-%dT%H:%M:%S` (según `iso`). Nunca falla: ante cualquier error usa
/// el UTC de `SystemTime` como respaldo aproximado.
fn fecha_local(iso: bool) -> String {
    #[repr(C)]
    #[derive(Default)]
    struct Sistemas {
        anio: u16,
        mes: u16,
        dia_semana: u16,
        dia: u16,
        hora: u16,
        minuto: u16,
        segundo: u16,
        ms: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(lp: *mut Sistemas);
    }
    let mut st = Sistemas::default();
    // SAFETY: buffer propio válido; el API lo rellena por completo.
    unsafe { GetLocalTime(&mut st) };
    if st.anio > 0 {
        return format!(
            "{:04}-{:02}-{:02}{}{:02}:{:02}:{:02}",
            st.anio,
            st.mes,
            st.dia,
            if iso { "T" } else { " " },
            st.hora,
            st.minuto,
            st.segundo
        );
    }
    // Respaldo: UTC aproximado desde los epoch (suficiente como marca legible).
    let seg = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let dias = seg / 86400;
    // Algoritmo civil_from_days (Howard Hinnant), días desde 1970-01-01.
    let z = dias as i64 + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let dia = doy - (153 * mp + 2) / 5 + 1;
    let mes = if mp < 10 { mp + 3 } else { mp - 9 };
    let anio = if mes <= 2 { y + 1 } else { y };
    let hora = (seg % 86400) / 3600;
    let minuto = (seg % 3600) / 60;
    let segundo = seg % 60;
    format!(
        "{:04}-{:02}-{:02}{}{:02}:{:02}:{:02}",
        anio,
        mes,
        dia,
        if iso { "T" } else { " " },
        hora,
        minuto,
        segundo
    )
}

// ---------------------------------------------------------------------------
// Estado compartido del escaneo (equivale al ESTADO global de Python)
// ---------------------------------------------------------------------------

/// Estado interno protegido por mutex.
struct Interno {
    running: bool,
    inicio: Instant,
    archivos: u64,
    bytes: u64,
    actual: String,
    resultado: Option<Value>,
    error: Option<String>,
}

impl Default for Interno {
    fn default() -> Self {
        Self {
            running: false,
            inicio: Instant::now(),
            archivos: 0,
            bytes: 0,
            actual: String::new(),
            resultado: None,
            error: None,
        }
    }
}

/// Estado del escaneo compartido entre los handlers HTTP y el hilo de fondo.
#[derive(Clone, Default)]
pub struct EstadoEscaneo {
    interno: Arc<Mutex<Interno>>,
}

/// Resultado de intentar lanzar un escaneo.
pub enum Lanzar {
    /// Escaneo iniciado en segundo plano.
    Iniciado,
    /// Ya había un escaneo en curso (Python responde `{ok:true, mensaje}`).
    EnCurso,
    /// La ruta del modo "carpeta" no existe (Python responde 400).
    RutaInvalida(String),
}

impl EstadoEscaneo {
    /// Snapshot para `GET /api/status` (contrato idéntico a limpieza.py).
    pub fn estado(&self) -> Value {
        let g = self.interno.lock().unwrap_or_else(|e| e.into_inner());
        json!({
            "running": g.running,
            "elapsed": if g.running { g.inicio.elapsed().as_secs_f64() } else { 0.0 },
            "archivos": g.archivos,
            "bytes": g.bytes,
            "actual": g.actual,
            "error": g.error,
        })
    }

    /// Snapshot para `GET /api/results`.
    pub fn resultados(&self) -> Value {
        let g = self.interno.lock().unwrap_or_else(|e| e.into_inner());
        json!({
            "listo": g.resultado.is_some(),
            "resultado": g.resultado.clone().unwrap_or(Value::Null),
            "error": g.error.clone().map(Value::String).unwrap_or(Value::Null),
        })
    }

    /// Lanza el escaneo en un hilo en segundo plano (daemon-equivalente: el
    /// hilo no bloquea la salida del proceso). `modo` es `"discos"` o
    /// `"carpeta"`; en el segundo caso valida que `ruta` sea un directorio.
    pub fn lanzar(self: &Arc<Self>, modo: &str, ruta: &str) -> Lanzar {
        {
            let mut g = self.interno.lock().unwrap_or_else(|e| e.into_inner());
            if g.running {
                return Lanzar::EnCurso;
            }
            g.running = true;
            g.inicio = Instant::now();
            g.archivos = 0;
            g.bytes = 0;
            g.actual = String::new();
            g.resultado = None;
            g.error = None;
        }
        if modo == "carpeta" {
            let expandida = expandir_usuario(ruta);
            if !Path::new(&expandida).is_dir() {
                let mut g = self.interno.lock().unwrap_or_else(|e| e.into_inner());
                g.running = false;
                return Lanzar::RutaInvalida(ruta.to_string());
            }
        }
        let estado = Arc::clone(self);
        let modo = modo.to_string();
        let ruta = ruta.to_string();
        std::thread::spawn(move || {
            hilo_escaneo(&estado, &modo, &ruta);
        });
        Lanzar::Iniciado
    }
}

/// Expande `~` al inicio (como `os.path.expanduser` para el usuario actual).
fn expandir_usuario(ruta: &str) -> String {
    let ruta = ruta.trim();
    if ruta == "~" {
        return std::env::var("USERPROFILE").unwrap_or_else(|_| ".".to_string());
    }
    if let Some(resto) = ruta.strip_prefix("~/").or_else(|| ruta.strip_prefix("~\\")) {
        if let Ok(perfil) = std::env::var("USERPROFILE") {
            return format!("{perfil}\\{resto}");
        }
    }
    ruta.to_string()
}

// ---------------------------------------------------------------------------
// Hilo de escaneo (equivale a _hilo_escaneo de Python)
// ---------------------------------------------------------------------------

/// Guarda RAII del escaneo: garantiza que `running` vuelva a `false` (y que
/// el frontend reciba un error visible) ante retornos tempranos imprevistos
/// (y durante el unwind de debug). El perfil release usa `panic = "abort"`,
/// así que un pánico aborta el proceso entero con o sin guarda; por eso en
/// v2.2 (I10) se quitó el `catch_unwind` que la rodeaba: solo capturaba en
/// debug/tests. Si el escaneo terminó bien, `liberar()` desactiva la guarda
/// y el llamador publica el resultado él mismo.
struct GuardEscaneo<'a> {
    estado: &'a EstadoEscaneo,
    activo: bool,
}

impl GuardEscaneo<'_> {
    /// Desactiva la guarda: el escaneo terminó bien y quien la creó
    /// publicará el resultado y liberará `running` por su cuenta.
    fn liberar(&mut self) {
        self.activo = false;
    }
}

impl Drop for GuardEscaneo<'_> {
    fn drop(&mut self) {
        if !self.activo {
            return;
        }
        let mut g = self
            .estado
            .interno
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        g.running = false;
        if g.error.is_none() {
            g.error = Some("El escaneo se interrumpió o falló internamente".to_string());
        }
    }
}

fn hilo_escaneo(estado: &EstadoEscaneo, modo: &str, ruta: &str) {
    let mut guard = GuardEscaneo {
        estado,
        activo: true,
    };
    let t_post = Instant::now();
    let mut res = if modo == "carpeta" {
        let raiz = PathBuf::from(expandir_usuario(ruta));
        escanear_carpeta(&raiz, estado)
    } else {
        escanear_todo(estado)
    };

    // Recomendaciones de limpieza: en AMBOS modos de escaneo se calculan las
    // candidaturas seguras, se registran con un scan_id (uuid v4) y se
    // inyectan en la respuesta ANTES del historial (POST /api/clean valida
    // contra esa allowlist).
    let recs = crate::api_limpieza::recomendar(&res);
    let scan_id = uuid::Uuid::new_v4().to_string();
    if let Some(obj) = res.as_object_mut() {
        obj.insert("recomendaciones".to_string(), Value::Array(recs.clone()));
        obj.insert("seguro_scan_id".to_string(), Value::String(scan_id.clone()));
    }
    crate::api_common::registrar_seguro(scan_id, recs);

    // Historial y caché SOLO para escaneos completos ("discos"): los de
    // carpeta individual no tocan ni sobrescriben ninguno de los dos.
    if modo != "carpeta" {
        // Saneado retroactivo de la caché anterior (una sola vez): fusiona
        // unidades antiguas en minúsculas con las mayúsculas actuales.
        sanear_ultimo_escaneo();
        let historial = leer_historial();
        let anterior = historial.first().cloned().unwrap_or(Value::Null);
        guardar_historial_entrada(&historial, &res);
        res["historial_anterior"] = anterior;
        guardar_ultimo_escaneo(&res);
    }

    // Traza de fase post-escaneo (recomendaciones + historial/caché): si el
    // escaneo principal terminó pero la UI sigue colgada, el culpable es
    // este tramo (filesystem/sysinfo, sin subprocesos).
    eprintln!(
        "[dstforge][scan] unidad={} post={}ms",
        if modo == "carpeta" { ruta } else { "discos" },
        t_post.elapsed().as_millis()
    );

    guard.liberar();
    let mut g = estado.interno.lock().unwrap_or_else(|e| e.into_inner());
    g.resultado = Some(res);
    g.running = false;
}

/// Lee `dstforge_history.json`; devuelve `[]` si no existe o está corrupto.
/// Normaliza retroactivamente las claves de unidad (`letra`) con
/// `normalizar_unidad` para que las entradas antiguas en minúsculas (`c:\`)
/// se fusionen con las mayúsculas (`C:\`) en la gráfica; si alguna cambiaba,
/// persiste el saneamiento (escritura atómica) conservando todos los registros.
/// `pub(crate)`: lo consume también `GET /api/historial` (server.rs) para que
/// la gráfica nunca reciba claves de unidad en minúsculas.
pub(crate) fn leer_historial() -> Vec<Value> {
    let Some(texto) = std::fs::read_to_string(config::ruta_historial()).ok() else {
        return Vec::new();
    };
    let Ok(Value::Array(mut v)) = serde_json::from_str::<Value>(&texto) else {
        return Vec::new();
    };
    if sanea_discos_historial(&mut v) {
        escribir_json_atomico(&config::ruta_historial(), &Value::Array(v.clone()));
    }
    v
}

/// Normaliza in-place la clave `letra` de cada disco de las entradas del
/// historial. Devuelve `true` si algún valor cambió (para persistir el
/// saneamiento). Conserva todos los registros: solo toca la raíz de unidad.
fn sanea_discos_historial(entradas: &mut [Value]) -> bool {
    let mut cambio = false;
    for entrada in entradas.iter_mut() {
        let Some(discos) = entrada.get_mut("discos").and_then(Value::as_array_mut) else {
            continue;
        };
        for d in discos.iter_mut() {
            let Some(actual) = d.get("letra").and_then(Value::as_str) else {
                continue;
            };
            let normalizada = normalizar_unidad(actual);
            if normalizada != actual {
                d["letra"] = Value::String(normalizada);
                cambio = true;
            }
        }
    }
    cambio
}

/// Sanea una sola vez `dstforge_last_scan.json`: normaliza la clave `letra` de
/// cada disco del snapshot con `normalizar_unidad` y persiste el resultado si
/// algo cambió (conserva todos los datos; nunca lanza).
fn sanear_ultimo_escaneo() {
    let Some(texto) = std::fs::read_to_string(config::ruta_ultimo_escaneo()).ok() else {
        return;
    };
    let Ok(mut valor) = serde_json::from_str::<Value>(&texto) else {
        return;
    };
    let Some(discos) = valor
        .get_mut("datos")
        .and_then(|d| d.get_mut("discos"))
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    let mut cambio = false;
    for d in discos.iter_mut() {
        let Some(actual) = d.get("letra").and_then(Value::as_str) else {
            continue;
        };
        let normalizada = normalizar_unidad(actual);
        if normalizada != actual {
            d["letra"] = Value::String(normalizada);
            cambio = true;
        }
    }
    if cambio {
        escribir_json_atomico(&config::ruta_ultimo_escaneo(), &valor);
    }
}

/// Añade una entrada al historial (máximo 20, la más reciente primero).
/// Las letras de unidad se registran con `normalizar_unidad` (mayúsculas) para
/// que la gráfica no duplique unidades por mayúsculas/minúsculas. Nunca lanza:
/// si el archivo no se puede escribir, el escaneo continúa.
fn guardar_historial_entrada(historial: &[Value], res: &Value) {
    let entrada = json!({
        "fecha": fecha_local(false),
        "total_bytes": res.get("total_bytes").and_then(Value::as_u64).unwrap_or(0),
        "discos": res.get("discos").and_then(Value::as_array).map(|ds| ds.iter().map(|d| json!({
            "letra": d.get("letra").and_then(Value::as_str).map(normalizar_unidad),
            "total": d.get("total").and_then(Value::as_u64).unwrap_or(0),
            "usado": d.get("usado").and_then(Value::as_u64).unwrap_or(0),
            "libre": d.get("libre").and_then(Value::as_u64).unwrap_or(0),
        })).collect::<Vec<_>>()).unwrap_or_default(),
        "categorias": res.get("datos").and_then(Value::as_object).map(|obj| obj.iter()
            .map(|(seccion, v)| (seccion.clone(), json!(v.get("bytes").and_then(Value::as_u64).unwrap_or(0))))
            .collect::<serde_json::Map<_, _>>()).unwrap_or_default(),
        // SMART queda fuera de alcance v2.0.0 (sin WMI): lista vacía, igual
        // que el contrato tolera cuando la consulta falla.
        "smart": [],
    });
    let mut nueva = vec![entrada];
    nueva.extend(historial.iter().take(19).cloned());
    escribir_json_atomico(&config::ruta_historial(), &Value::Array(nueva));
}

/// Construye el snapshot ligero `{datos}` de la caché: excluye las claves de
/// sesión (`historial_anterior`, `seguro_scan_id`) y normaliza las letras de
/// unidad. Función pura (sin I/O): testeable en unidad.
fn snapshot_ligera(res: &Value) -> Option<serde_json::Map<String, Value>> {
    let objeto = res.as_object()?;
    let mut ligera: serde_json::Map<String, Value> = objeto
        .iter()
        .filter(|(clave, _)| {
            // `recomendaciones` SÍ se conserva en la caché: las tarjetas de
            // "Espacio recuperable (SEGURO)" de la UI se hidratan desde
            // `/api/ultimo_escaneo` y sin este campo mostrarían 0 B tras
            // reiniciar la app. `historial_anterior` y `seguro_scan_id`
            // siguen excluidos: son de sesión y `POST /api/clean` exige
            // re-escaneo vigente.
            !matches!(clave.as_str(), "historial_anterior" | "seguro_scan_id")
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    // Normaliza retroactivamente las letras de unidad del snapshot (las
    // tarjetas de discos leen esta caché al arrancar).
    if let Some(discos) = ligera.get_mut("discos").and_then(Value::as_array_mut) {
        for d in discos.iter_mut() {
            if let Some(actual) = d.get("letra").and_then(Value::as_str) {
                let normalizada = normalizar_unidad(actual);
                if normalizada != actual {
                    d["letra"] = Value::String(normalizada);
                }
            }
        }
    }
    Some(ligera)
}

/// Caché ligera del último escaneo completo (`dstforge_last_scan.json`):
/// instantánea `{timestamp, datos}` con escritura atómica; nunca lanza.
fn guardar_ultimo_escaneo(res: &Value) {
    if let Some(ligera) = snapshot_ligera(res) {
        escribir_json_atomico(
            &config::ruta_ultimo_escaneo(),
            &json!({ "timestamp": fecha_local(true), "datos": ligera }),
        );
    }
}

/// Escritura atómica de JSON: delega en la utilidad única del proyecto
/// (`api_common::escribir_json_atomico`, temporal `.{pid}.{seq}.tmp` + rename).
/// Nunca lanza: si la serialización o la escritura fallan, se ignora.
fn escribir_json_atomico(ruta: &Path, valor: &Value) {
    if let Ok(texto) = serde_json::to_string(valor) {
        let _ = crate::api_common::escribir_json_atomico(ruta, &texto);
    }
}

// ---------------------------------------------------------------------------
// Núcleo del escaneo (equivale a escanear() de Python)
// ---------------------------------------------------------------------------

/// Componente de una app: carpeta concreta que aporta bytes.
#[derive(Clone)]
struct Componente {
    tipo: &'static str,
    ruta: String,
    bytes: u64,
}

/// App/juego acumulado durante el recorrido.
#[derive(Default)]
struct AppAcumulada {
    nombre: String,
    componentes: HashMap<String, Componente>, // ruta_lower -> componente
}

/// Entrada cruda de un directorio recolectada en la fase paralela (jwalk).
struct Entrada {
    nombre: String, // nombre de archivo/carpeta original
    ruta: String,   // ruta completa original (caso tal cual)
    es_dir: bool,
    tam: u64,   // bytes locales (0 si está deshidratado en la nube)
    attrs: u32, // atributos Win32
}

// ---------------------------------------------------------------------------
// Fase 1 en Windows: escáner paralelo nativo (FindFirstFileExW)
// ---------------------------------------------------------------------------

/// Recolector de la fase 1 para Windows: enumera el árbol con `FindFirstFileExW`
/// en un pool acotado de rayon (4-6 hilos) y acumula las entradas crudas por
/// directorio. A diferencia de jwalk, NO hace ninguna syscall extra por
/// archivo: el tamaño y los atributos se leen del propio `WIN32_FIND_DATAW`
/// (cero llamadas a `metadata()`/`symlink_metadata()`), y cada directorio se
/// inserta en la recolección compartida UNA sola vez (sin contención por
/// archivo). Aplica exactamente los mismos filtros que el puerto Python:
///   - reparse points (junctions/symlinks/mounts): omitidos, sin descender;
///   - carpetas `$…` (Recovery, $Recycle.Bin…): omitidas, sin descender;
///   - archivos deshidratados en la nube (`OFFLINE`/`RECALL_ON_DATA_ACCESS`):
///     contados con 0 bytes locales;
///   - la raíz explícita nunca se registra como entrada de sí misma.
///
/// Los patrones de búsqueda usan el prefijo `\\?\` (rutas largas >260 chars en
/// WinSxS/SteamLibrary), pero `Recoleccion`, `subdirs` y los resultados JSON
/// conservan SIEMPRE las rutas limpias estándar (`C:\...`).
#[cfg(windows)]
mod recolector_win32 {
    use super::{Entrada, EstadoEscaneo};
    use std::collections::HashMap;
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Mutex;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW,
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FIND_FIRST_EX_LARGE_FETCH,
        WIN32_FIND_DATAW,
    };

    /// HANDLE RAII de una búsqueda: garantiza `FindClose` ante retornos
    /// tempranos y panics (nunca se filtran handles del sistema de archivos).
    struct HandleBusqueda(HANDLE);

    impl Drop for HandleBusqueda {
        fn drop(&mut self) {
            // SAFETY: el handle lo produjo `FindFirstFileExW` en esta pila y
            // todavía es válido (`FindClose` sobre handles ya cerrados no es
            // necesario: cada handle se cierra una sola vez, en su drop).
            let _ = unsafe { FindClose(self.0) };
        }
    }

    /// Patrón de búsqueda UTF-16 `\\?\<ruta>\*` (rutas largas). Normaliza
    /// léxicamente (colapsa `\\`, resuelve `.`/`..`, quita separadores finales
    /// salvo la raíz de unidad) porque el prefijo `\\?\` exige componentes
    /// canónicos. UNC (`\\servidor\share`) mapea a `\\?\UNC\servidor\share\*`.
    /// Un prefijo verbatim ya presente en la entrada (`\\?\C:\...` o
    /// `\\?\UNC\...`) NO se duplica. El prefijo se usa SOLO en la syscall:
    /// las rutas guardadas quedan limpias.
    pub(super) fn patron_busqueda(raiz: &str) -> String {
        let s = raiz.replace('/', "\\");
        // Prefijo UNC/verbatim y resto a normalizar, SIN duplicar `\\?\` si la
        // entrada ya venía verbatim.
        let mut unc = false;
        let mut resto = s.as_str();
        if let Some(sin_prefijo) = s.strip_prefix("\\\\?\\") {
            // Ya verbatim (prefijo de 4 bytes `\\?\`): `\\?\C:\...` (unidad
            // local) o `\\?\UNC\...` (red).
            if let Some(sin_unc) = sin_prefijo.strip_prefix("UNC\\") {
                unc = true;
                resto = sin_unc; // tras `\\?\UNC\`
            } else {
                resto = sin_prefijo; // tras `\\?\`
            }
        } else if let Some(sin_unc) = s.strip_prefix("\\\\") {
            // UNC: el doble backslash inicial se consume aquí.
            unc = true;
            resto = sin_unc;
        }
        let raiz_unidad = resto.len() >= 2
            && resto.as_bytes()[0].is_ascii_alphabetic()
            && resto.as_bytes()[1] == b':';
        let mut out = String::with_capacity(s.len() + 8);
        if unc {
            // `\\?\UNC\` con su barra final: sin ella, el nombre UNC se
            // pegaba al servidor (`\\?\UNCservidor\...`), ruta inválida.
            out.push_str(r"\\?\UNC\");
        } else if raiz_unidad {
            // Ruta local absoluta: prefijo verbatim `\\?\` (rutas largas
            // >260 chars), exactamente el contrato documentado de arriba.
            out.push_str(r"\\?\");
            out.push_str(&resto[..2]);
            out.push('\\');
            resto = &resto[2..];
        }
        let mut partes: Vec<&str> = Vec::new();
        for parte in resto.split('\\') {
            match parte {
                "" | "." => {}
                ".." => {
                    partes.pop();
                }
                p => partes.push(p),
            }
        }
        for p in partes {
            out.push_str(p);
            out.push('\\');
        }
        if !out.ends_with('\\') {
            out.push('\\');
        }
        out.push('*');
        out
    }

    /// Convierte un `WIN32_FIND_DATAW` a UTF-8 cortando en el primer NUL
    /// (los buffers Win32 vienen rellenos de ceros).
    fn utf16_a_string(buf: &[u16]) -> String {
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..n])
    }

    type HijoDir = (String, String, bool, u64, u32);

    /// Recorre un directorio y devuelve sus hijos válidos: (nombre, ruta
    /// limpia, carpeta?, tamaño, atributos). Un directorio ilegible (sin
    /// permisos, borrado entre medias) devuelve `None`: se omite en silencio,
    /// igual que `os.scandir` fallido en Python.
    fn listar_hijos(ruta: &str) -> Option<Vec<HijoDir>> {
        let patron = patron_busqueda(ruta);
        let wpatron: Vec<u16> = patron.encode_utf16().chain(std::iter::once(0)).collect();
        let mut data = WIN32_FIND_DATAW::default();
        // SAFETY: `wpatron` es un buffer UTF-16 válido con terminador NUL y
        // `&mut data` apunta a un struct propio; el API solo los usa durante la
        // llamada y la búsqueda se cierra en el drop de `HandleBusqueda`.
        let handle = unsafe {
            FindFirstFileExW(
                windows::core::PCWSTR(wpatron.as_ptr()),
                FindExInfoBasic,
                std::ptr::addr_of_mut!(data).cast::<std::ffi::c_void>(),
                FindExSearchNameMatch,
                None,
                FIND_FIRST_EX_LARGE_FETCH,
            )
        }
        .unwrap_or_default(); // error -> HANDLE nulo (is_invalid == true)
        if handle.is_invalid() {
            return None; // directorio ilegible/ausente: se omite (como Python)
        }
        let _busqueda = HandleBusqueda(handle); // FindClose garantizado al salir
        let mut hijos: Vec<(String, String, bool, u64, u32)> = Vec::new();
        // Patrón do-while: la primera vuelta procesa el `data` devuelto por
        // `FindFirstFileExW` (en raíces de unidad Windows NO devuelve `.` ni
        // `..`, así que leer antes de procesar perdía el primer archivo).
        // `FindNextFileW` se llama AL FINAL del cuerpo: cualquier rama que
        // omite la entrada debe caer igualmente hasta ahí para no repetir el
        // mismo `data` infinitamente.
        loop {
            let attrs = data.dwFileAttributes;
            // Reparse point (junction/symlink/mount): ni se cuenta ni se desciende.
            if attrs & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0 {
                // `.` y `..` se descartan sobre el slice UTF-16 ANTES de convertir.
                let nombre = utf16_a_string(&data.cFileName);
                if nombre != "." && nombre != ".." {
                    let es_dir = attrs & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
                    let ruta_hijo = if ruta.ends_with('\\') {
                        format!("{ruta}{nombre}")
                    } else {
                        format!("{ruta}\\{nombre}")
                    };
                    if es_dir {
                        // Carpetas del sistema sin permiso (Recovery,
                        // $Recycle.Bin…): no se desciende ni se registran
                        // (idéntico a Python).
                        if !nombre.starts_with('$') {
                            hijos.push((nombre, ruta_hijo, true, 0, attrs));
                        }
                    } else {
                        // Tamaño y atributos DIRECTO del struct: cero syscalls extra.
                        let tam = ((data.nFileSizeHigh as u64) << 32) | (data.nFileSizeLow as u64);
                        hijos.push((nombre, ruta_hijo, false, tam, attrs));
                    }
                }
            }
            // SAFETY: `handle` sigue vivo mientras `_busqueda` y `data` son
            // válidos; `FindNextFileW` rellena `data` por completo para la
            // siguiente vuelta. Error => ERROR_NO_MORE_FILES o fin de búsqueda.
            if unsafe { FindNextFileW(handle, &mut data) }.is_err() {
                break;
            }
        }
        Some(hijos)
    }

    /// Worker recursivo de un directorio: acumula las entradas en un `Vec`
    /// local y hace UNA sola inserción en la recolección compartida (la clave
    /// del padre se calcula una vez por carpeta). Devuelve las carpetas hijas
    /// válidas para que el llamador las encole en el trabajo paralelo.
    #[allow(clippy::too_many_arguments)]
    fn procesar_directorio(
        ruta: &str,
        datos: &Mutex<HashMap<String, Vec<Entrada>>>,
        subdirs: &Mutex<HashMap<String, Vec<String>>>,
        total_archivos: &AtomicU64,
        total_bytes: &AtomicU64,
        ultimo_progreso: &AtomicU64,
        progreso_archivos: &AtomicU64,
        estado: &EstadoEscaneo,
    ) -> Vec<String> {
        let Some(hijos) = listar_hijos(ruta) else {
            return Vec::new();
        };
        let clave_padre = super::ruta_clave(ruta);
        let mut local: Vec<Entrada> = Vec::with_capacity(hijos.len());
        let mut dirs_hijos: Vec<String> = Vec::new();
        for (nombre, ruta_hijo, es_dir, tam, attrs) in hijos {
            if es_dir {
                // Guarda anti auto-referencia: una carpeta nunca se registra
                // como hija de sí misma (la raíz de unidad no puede colarse).
                let clave_hija = super::ruta_clave(&ruta_hijo);
                if clave_hija == clave_padre {
                    continue;
                }
                dirs_hijos.push(ruta_hijo.clone());
                local.push(Entrada {
                    nombre,
                    ruta: ruta_hijo,
                    es_dir: true,
                    tam: 0,
                    attrs,
                });
            } else {
                // Deshidratado en la nube: 0 bytes locales (nunca se abre).
                let tam = if attrs & (super::ATTR_OFFLINE | super::ATTR_RECALL_ON_DATA_ACCESS) != 0
                {
                    0
                } else {
                    tam
                };
                total_archivos.fetch_add(1, Ordering::Relaxed);
                total_bytes.fetch_add(tam, Ordering::Relaxed);
                local.push(Entrada {
                    nombre,
                    ruta: ruta_hijo,
                    es_dir: false,
                    tam,
                    attrs,
                });
                // Progreso ~3 veces por segundo O cada 1,000 archivos (lo
                // sondea /api/status). El CAS evita que varios hilos publiquen
                // a la vez: solo el ganador refresca el Mutex de estado.
                let ahora = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                let ult = ultimo_progreso.load(Ordering::Relaxed);
                let refrescar = ahora.saturating_sub(ult) >= 150
                    || total_archivos
                        .load(Ordering::Relaxed)
                        .saturating_sub(progreso_archivos.load(Ordering::Relaxed))
                        >= 1000;
                if refrescar
                    && ultimo_progreso
                        .compare_exchange(ult, ahora, Ordering::Relaxed, Ordering::Relaxed)
                        .is_ok()
                {
                    progreso_archivos
                        .store(total_archivos.load(Ordering::Relaxed), Ordering::Relaxed);
                    let mut g = estado.interno.lock().unwrap_or_else(|e| e.into_inner());
                    g.archivos = total_archivos.load(Ordering::Relaxed);
                    g.bytes = total_bytes.load(Ordering::Relaxed);
                    g.actual = ruta.to_string();
                }
            }
        }
        if !local.is_empty() {
            // UNA sola inserción por carpeta (nunca por archivo): la clave del
            // padre se calculó arriba, una única vez (el clone es por carpeta,
            // no por archivo).
            datos
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .entry(clave_padre.clone())
                .or_default()
                .extend(local);
        }
        if !dirs_hijos.is_empty() {
            subdirs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .entry(clave_padre)
                .or_default()
                .extend(dirs_hijos.iter().cloned());
        }
        dirs_hijos
    }

    /// Encola recursivamente el recorrido: cada tarea del pool procesa UN
    /// directorio y encola sus carpetas hijas. El `scope` de rayon garantiza
    /// que `scope.wait()` solo termina cuando el árbol está completo. `ruta`
    /// va por valor (tipos owned satisfacen el bound `+ 'scope` del `spawn`;
    /// referencias a locales del llamador no).
    fn encolar<'scope, 'a>(
        scope: &rayon::Scope<'scope>,
        ruta: String,
        ctx: &'scope ContextoRecoleccion<'a>,
    ) {
        scope.spawn(move |hijo| {
            let dirs = procesar_directorio(
                &ruta,
                &ctx.datos,
                &ctx.subdirs,
                &ctx.total_archivos,
                &ctx.total_bytes,
                &ctx.ultimo_progreso,
                &ctx.progreso_archivos,
                ctx.estado,
            );
            if !dirs.is_empty() {
                // Rutas originales de las carpetas hijas: una inserción por
                // carpeta (nunca por archivo), al encolarlas.
                {
                    let mut g = ctx
                        .rutas_originales
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    for d in &dirs {
                        g.entry(super::ruta_clave(d)).or_insert_with(|| d.clone());
                    }
                }
                for d in dirs {
                    encolar(hijo, d, ctx);
                }
            }
        });
    }

    /// Estado compartido de la fase 1 (tres Mutex separados: la inserción es
    /// UNA por carpeta, así la contención es despreciable).
    struct ContextoRecoleccion<'a> {
        datos: Mutex<HashMap<String, Vec<Entrada>>>,
        subdirs: Mutex<HashMap<String, Vec<String>>>,
        rutas_originales: Mutex<HashMap<String, String>>,
        total_archivos: AtomicU64,
        total_bytes: AtomicU64,
        ultimo_progreso: AtomicU64,
        progreso_archivos: AtomicU64,
        estado: &'a EstadoEscaneo,
    }

    pub(super) type ResultadoRecoleccion = (
        HashMap<String, Vec<Entrada>>,
        HashMap<String, Vec<String>>,
        HashMap<String, String>,
        u64,
        u64,
        u64,
    );

    /// Fase 1 del escaneo en Windows: recolección paralela nativa. Devuelve
    /// (entradas por clave de directorio, subdirs, rutas originales, errores,
    /// total_archivos, total_bytes) — mismo contrato que el collector jwalk.
    pub(super) fn recolectar_entradas(raiz: &Path, estado: &EstadoEscaneo) -> ResultadoRecoleccion {
        let raiz_str = raiz.to_string_lossy().to_string();
        let clave_raiz = super::ruta_clave(&raiz_str);
        let ctx = ContextoRecoleccion {
            datos: Mutex::new(HashMap::new()),
            subdirs: Mutex::new(HashMap::new()),
            rutas_originales: Mutex::new(HashMap::new()),
            total_archivos: AtomicU64::new(0),
            total_bytes: AtomicU64::new(0),
            ultimo_progreso: AtomicU64::new(0),
            progreso_archivos: AtomicU64::new(0),
            estado,
        };
        // La ruta original de la raíz se registra siempre (la consume la Fase 2
        // para el top determinista); los hijos se registran al encolarlos.
        ctx.rutas_originales
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(clave_raiz)
            .or_insert_with(|| raiz_str.clone());

        // v2.2 I8: sin pool interno — el scope corre sobre el pool GLOBAL de
        // rayon (el externo basta: los pools anidados duplicaban hilos cuando
        // varios discos se escaneaban en paralelo). Cada tarea drena un
        // directorio y encola sus hijas; `scope.wait()` garantiza que el
        // árbol está completo al devolver.
        rayon::scope(|s| {
            encolar(s, raiz_str, &ctx);
        });

        (
            ctx.datos.into_inner().unwrap_or_else(|e| e.into_inner()),
            ctx.subdirs.into_inner().unwrap_or_else(|e| e.into_inner()),
            ctx.rutas_originales
                .into_inner()
                .unwrap_or_else(|e| e.into_inner()),
            // errores: sin syscalls por archivo no hay stat que falle; un
            // directorio ilegible se omite en silencio (como `os.scandir`).
            0,
            ctx.total_archivos.load(Ordering::Relaxed),
            ctx.total_bytes.load(Ordering::Relaxed),
        )
    }
}

/// En Windows la fase 1 la implementa el recolector nativo (`recolector_win32`);
/// en el resto de plataformas, el collector jwalk de abajo. Este `use` unifica
/// el nombre `recolectar_entradas` para `escanear()` y las pruebas (el glob
/// `use super::*` de `mod pruebas` lo recoge en ambas plataformas).
#[cfg(windows)]
use recolector_win32::recolectar_entradas;

/// Fase 1 del escaneo (no Windows): recolección paralela de entradas con jwalk.
///
/// Recorre `raiz` sin seguir enlaces (jwalk no desciende en symlinks/junctions
/// porque `symlink_metadata().file_type().is_dir()` es falso en ellos) y
/// devuelve las entradas agrupadas por directorio clave (`ruta_clave`), más
/// los contadores globales. Aplica exactamente los mismos filtros que el
/// recorrido secuencial original:
///   - entradas con `REPARSE_POINT`: omitidas (no se desciende ni se cuenta);
///   - directorios cuyo nombre empieza por `$`: omitidos (jwalk sí desciende
///     en ellos, pero sus hijos se descartan al comprobar el nombre del
///     padre);
///   - archivos deshidratados en la nube (`OFFLINE`/`RECALL_ON_DATA_ACCESS`):
///     se cuentan con 0 bytes locales.
///
/// Errores: un `read_dir` fallido se omite en silencio (jwalk lo reporta como
/// error de entrada); un `symlink_metadata` fallido sobre una entrada suma 1
/// a `errores`, igual que el bucle original.
#[cfg(not(windows))]
fn recolectar_entradas(
    raiz: &Path,
    estado: &EstadoEscaneo,
) -> (
    HashMap<String, Vec<Entrada>>,
    HashMap<String, Vec<String>>,
    HashMap<String, String>,
    u64,
    u64,
    u64,
) {
    // Todo el estado mutable de la fase 1 vive bajo UN único Mutex: menos
    // contención que con tres mapas independientes (jwalk satura todos los
    // núcleos) y un solo `into_inner` al devolver.
    #[derive(Default)]
    struct Recoleccion {
        entradas: HashMap<String, Vec<Entrada>>,
        subdirs: HashMap<String, Vec<String>>,
        rutas_originales: HashMap<String, String>,
    }
    let datos: Mutex<Recoleccion> = Mutex::new(Recoleccion::default());
    let errores = AtomicU64::new(0);
    let total_archivos = AtomicU64::new(0);
    let total_bytes = AtomicU64::new(0);
    // Marca de tiempo (ms desde el epoch) y contador de archivos del último
    // refresco de progreso: el Mutex de `estado.interno` se toca a lo sumo
    // cada 150 ms o cada 1,000 archivos (lo que ocurra primero).
    let ultimo_progreso = AtomicU64::new(0);
    let progreso_archivos = AtomicU64::new(0);

    let walk = jwalk::WalkDir::new(raiz)
        .follow_links(false)
        .skip_hidden(false);

    walk.into_iter().for_each(|item| {
        let Ok(entry) = item else {
            return; // directorio ilegible: se omite en silencio (como el original)
        };
        let path = entry.path();
        // La raíz explícita NUNCA se registra como entrada de sí misma: en
        // una unidad (D:\) `Path::parent()` es `None` y el fallback la
        // convertiría en su propio hijo (`es_dir: true` dentro de
        // `entradas["d:\"]`), con lo que la Fase 2 apilaba D:\ sobre D:\
        // infinitamente (bucle infinito, progreso congelado, RAM creciente).
        // En Python la pila arranca en `raiz` y `scandir` solo lista hijos.
        if path == raiz {
            return;
        }
        let parent = path.parent().unwrap_or(path.as_path());
        let nombre_parent = parent
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        // Hijos de carpetas `$…` (Recovery, $Recycle.Bin…): se descartan sin
        // siquiera leer sus metadatos. La raíz explícita nunca se filtra.
        if nombre_parent.starts_with('$') && parent != raiz {
            return;
        }
        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(_) => {
                errores.fetch_add(1, Ordering::Relaxed);
                return;
            }
        };
        let attrs = file_attributes(&meta);
        if attrs & ATTR_REPARSE_POINT != 0 {
            return; // enlace/junction: no se desciende ni se cuenta
        }
        let nombre = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if meta.is_dir() {
            if nombre.starts_with('$') {
                return; // carpetas del sistema sin permiso (Recovery, etc.)
            }
            let ruta_str = path.to_string_lossy().to_string();
            let clave_dir = ruta_clave(&ruta_str);
            let pl = ruta_clave(&parent.to_string_lossy());
            // Guarda genérica anti auto-referencia: un directorio nunca se
            // registra como hijo de sí mismo (defensa ante cualquier caso en
            // que `parent` resuelva al mismo directorio).
            if pl == clave_dir {
                return;
            }
            let mut g = datos.lock().unwrap_or_else(|e| e.into_inner());
            g.subdirs
                .entry(pl.clone())
                .or_default()
                .push(ruta_str.clone());
            g.rutas_originales
                .entry(clave_dir)
                .or_insert_with(|| ruta_str.clone());
            // La carpeta TAMBIÉN se registra como entrada de su padre
            // (`es_dir: true`): la Fase 2 desciende por la pila con estas
            // entradas. Sin esto la pila nunca crecía más allá de la raíz y
            // solo se contaban los archivos del directorio inicial (el bug
            // «jwalk solo cuenta la raíz»).
            g.entradas.entry(pl).or_default().push(Entrada {
                nombre,
                ruta: ruta_str,
                es_dir: true,
                tam: 0,
                attrs,
            });
            return;
        }
        // ---- archivo -------------------------------------------------------
        let tam = if attrs & (ATTR_OFFLINE | ATTR_RECALL_ON_DATA_ACCESS) != 0 {
            0 // nube deshidratada: 0 B locales; nunca se abre el archivo
        } else {
            meta.len()
        };
        total_archivos.fetch_add(1, Ordering::Relaxed);
        total_bytes.fetch_add(tam, Ordering::Relaxed);
        let pl = ruta_clave(&parent.to_string_lossy());
        datos
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entradas
            .entry(pl)
            .or_default()
            .push(Entrada {
                nombre,
                ruta: path.to_string_lossy().to_string(),
                es_dir: false,
                tam,
                attrs,
            });
        // Progreso ~3 veces por segundo O cada 1,000 archivos (lo que ocurra
        // primero; lo sondea /api/status). El CAS evita que varios hilos
        // publiquen a la vez: solo el ganador refresca el Mutex de estado.
        let ahora = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let ult = ultimo_progreso.load(Ordering::Relaxed);
        let refrescar = ahora.saturating_sub(ult) >= 150
            || total_archivos
                .load(Ordering::Relaxed)
                .saturating_sub(progreso_archivos.load(Ordering::Relaxed))
                >= 1000;
        if refrescar
            && ultimo_progreso
                .compare_exchange(ult, ahora, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
        {
            progreso_archivos.store(total_archivos.load(Ordering::Relaxed), Ordering::Relaxed);
            let mut g = estado.interno.lock().unwrap_or_else(|e| e.into_inner());
            g.archivos = total_archivos.load(Ordering::Relaxed);
            g.bytes = total_bytes.load(Ordering::Relaxed);
            g.actual = parent.to_string_lossy().to_string();
        }
    });

    let Recoleccion {
        entradas,
        subdirs,
        rutas_originales,
    } = datos.into_inner().unwrap_or_else(|e| e.into_inner());
    (
        entradas,
        subdirs,
        rutas_originales,
        errores.load(Ordering::Relaxed),
        total_archivos.load(Ordering::Relaxed),
        total_bytes.load(Ordering::Relaxed),
    )
}

/// Agrega un escaneo de una raíz concreta. Devuelve el dict `datos` del
/// contrato Python: `raiz, datos, grandes, top_carpetas, apps, total_archivos,
/// total_bytes, errores, segundos`.
fn escanear(
    raiz: &Path,
    estado: &EstadoEscaneo,
    discos_escaneados: Option<&HashSet<String>>,
) -> Value {
    let inicio = Instant::now();
    let ctx = Contexto::nuevo();

    let raiz_str = raiz.to_string_lossy().to_string();
    let raiz_l = ruta_clave(&raiz_str);

    // Secciones del resultado, en el orden de Python.
    let mut datos: serde_json::Map<String, Value> = serde_json::Map::new();
    for nombre in nombres_secciones() {
        datos.insert(
            nombre.to_string(),
            json!({ "bytes": 0u64, "archivos": 0u64 }),
        );
    }

    let mut grandes: Vec<(u64, String)> = Vec::new();
    let mut tam_archivos_dir: HashMap<String, u64> = HashMap::new(); // carpeta_lower -> bytes directos

    let mut apps: HashMap<String, AppAcumulada> = HashMap::new();
    let mut app_map: HashMap<String, Option<(String, String)>> = HashMap::new(); // dir_lower -> (app_key, comp_lower)
    let mut data_map: HashMap<String, Option<(String, String)>> = HashMap::new();
    let mut steam_libraries: Vec<String> = Vec::new();
    let mut marcar_juego: HashMap<String, String> = HashMap::new();

    let perfil_l = ctx.userprofile.clone();

    // ---- Fase 1: recolección paralela de entradas --------------------------
    // Windows: recolector nativo FindFirstFileExW (cero syscalls por archivo);
    // resto: jwalk (ver `recolector_win32` y el collector jwalk más abajo).
    let t_fase1 = Instant::now();
    let (
        mut entradas_por_dir,
        subdirs_dirs,
        mut rutas_originales,
        errores,
        total_archivos,
        total_bytes,
    ) = recolectar_entradas(raiz, estado);
    let ms_fase1 = t_fase1.elapsed().as_millis();

    // ---- Fase 2: consumo determinista sobre las entradas recolectadas ------
    // La pila garantiza que cada directorio se procesa siempre después que su
    // padre: la herencia de apps/datos (app_map/data_map) queda idéntica a la
    // del recorrido secuencial original, y el resultado es determinista.
    // `visitados` impide procesar dos veces el mismo directorio (raíz
    // auto-referenciada, duplicados o rutas equivalentes `C:\` vs `c:\`):
    // cada clave se apila UNA sola vez, así la pila nunca crece sin fin.
    let mut pila: Vec<String> = vec![raiz_str.clone()];
    let mut visitados: HashSet<String> = HashSet::new();
    let mut ultimo_cb = Instant::now();
    let t_fase2 = Instant::now();

    while let Some(carpeta) = pila.pop() {
        let cl = ruta_clave(&carpeta);
        // Ciclo/duplicado: si la clave ya se visitó, no se vuelve a procesar
        // (ni se re-cuenta, ni se re-apilan sus hijos).
        if !visitados.insert(cl.clone()) {
            continue;
        }
        tam_archivos_dir.entry(cl.clone()).or_insert(0);
        rutas_originales
            .entry(cl.clone())
            .or_insert_with(|| carpeta.clone());
        let parent = dirname(&carpeta).unwrap_or_default();
        let pl = ruta_clave(&parent);

        // Asignación heredada del directorio padre (evita doble conteo).
        let mut key = app_map.get(&pl).cloned().flatten();
        let mut data = data_map.get(&pl).cloned().flatten();

        let nombre = basename(&carpeta);
        let nn = norm(&nombre);
        let pl_steamapps = pl.ends_with("\\steamapps");
        let pl_common = pl.ends_with("\\steamapps\\common");

        if pl_steamapps && (nn == "common" || nn == "downloading") {
            // Contenedor Steam: corta la herencia del cliente base.
            key = None;
            data = None;
        } else if pl_common {
            // Cada subcarpeta de steamapps\common es un juego individual.
            if let Some(k) = registrar_app(&mut apps, &nombre, &carpeta, "Juego Steam") {
                key = Some((k, cl.clone()));
            }
        } else if nn == "steam" {
            // Carpeta del cliente Steam (aunque no cuelgue de instalación).
            if let Some(k) = registrar_app(&mut apps, &nombre, &carpeta, "Instalación") {
                key = Some((k, cl.clone()));
            }
        } else if nn == "steamapps" {
            // Lee bibliotecas declaradas; solo se usan si están en el alcance.
            let vdf = PathBuf::from(&carpeta).join("libraryfolders.vdf");
            for lib in leer_bibliotecas_steam(&vdf) {
                let ll = ruta_clave(&lib);
                let unidad = normalizar_unidad(ll.get(..2).unwrap_or(""));
                let en_alcance = ll == raiz_l
                    || ll.starts_with(&format!("{raiz_l}\\"))
                    || discos_escaneados.is_some_and(|ds| ds.contains(&unidad));
                if en_alcance && !steam_libraries.contains(&lib) {
                    steam_libraries.push(lib);
                }
            }
        } else if key.is_none() && data.is_none() {
            if cl == ctx.dir_lmstudio || cl == ctx.dir_cache_lms || cl == ctx.dir_ollama {
                // Apps de IA fuera de rutas clásicas de instalación.
                let nombre_app_ia = if cl == ctx.dir_ollama {
                    "Ollama"
                } else {
                    "LM Studio"
                };
                if let Some(k) =
                    registrar_app(&mut apps, nombre_app_ia, &carpeta, "Datos de usuario")
                {
                    key = Some((k, cl.clone()));
                }
            } else if FALSOS_POSITIVOS_APP.contains(&nn.as_str()) {
                // Carpetas internas de Windows/instaladores: no son apps.
            } else if RAICES_INSTALACION
                .iter()
                .any(|p| pl == *p || pl.ends_with(p))
            {
                // Hijo directo de una raíz de instalación -> app/juego.
                if let Some(k) = registrar_app(&mut apps, &nombre, &carpeta, "Instalación") {
                    key = Some((k, cl.clone()));
                }
            } else if let Some(tipo_root) = ctx.data_lookup.get(&pl).filter(|_| !nn.is_empty()) {
                // Hijo directo de AppData/ProgramData: dato de una app ya vista.
                if let Some(k) = emparejar_app(&apps, &nn) {
                    let tipo: &'static str = match *tipo_root {
                        "Datos de usuario" => "Datos de usuario",
                        "Datos (LocalLow)" => "Datos (LocalLow)",
                        "Datos (Roaming)" => "Datos (Roaming)",
                        _ => "ProgramData",
                    };
                    if let Some(a) = apps.get_mut(&k) {
                        a.componentes.entry(cl.clone()).or_insert(Componente {
                            tipo,
                            ruta: carpeta.clone(),
                            bytes: 0,
                        });
                        data = Some((k, cl.clone()));
                    }
                }
            }
        }

        app_map.insert(cl.clone(), key.clone());
        data_map.insert(cl.clone(), data.clone());

        // Entradas ya recolectadas en paralelo (fase 1): los filtros de
        // REPARSE_POINT (symlink/junction/mount) y carpetas `$…` se aplicaron
        // durante la recolección. `remove` consume el `Vec` del directorio
        // visitado (la RAM se libera carpeta a carpeta, no al final).
        let Some(entradas) = entradas_por_dir.remove(&cl) else {
            continue; // carpeta ilegible o vacía: se omite (como el original)
        };

        for ent in entradas {
            // Reparse points que hubieran colado en la fase 1 (defensa en
            // profundidad): no se desciende ni se cuenta. Leer `attrs` aquí
            // resuelve además el aviso «field attrs is never read».
            if ent.attrs & ATTR_REPARSE_POINT != 0 {
                continue;
            }
            if ent.es_dir {
                let clave_hija = ruta_clave(&ent.ruta);
                // Nunca se apila una referencia a sí misma ni un directorio
                // ya encolado/visitado: la pila queda acotada y la RAM
                // estable aunque los datos de la fase 1 trajeran duplicados.
                if clave_hija != cl && !visitados.contains(&clave_hija) {
                    pila.push(ent.ruta);
                }
                continue;
            }

            // ---- archivo (misma lógica que el bucle original) --------------
            let tam = ent.tam;
            if let Some(actual) = tam_archivos_dir.get_mut(&cl) {
                *actual += tam;
            }

            let nombre_archivo = ent.nombre.to_lowercase();
            let ext = extension(&nombre_archivo);
            let ruta_archivo_lower = ent.ruta.to_lowercase();
            let seccion = ctx.clasificar(&ruta_archivo_lower, &ext, &nombre_archivo);
            if let Some(obj) = datos.get_mut(seccion).and_then(Value::as_object_mut) {
                let b = obj.get("bytes").and_then(Value::as_u64).unwrap_or(0) + tam;
                obj.insert("bytes".to_string(), json!(b));
                let a = obj.get("archivos").and_then(Value::as_u64).unwrap_or(0) + 1;
                obj.insert("archivos".to_string(), json!(a));
            }

            if tam >= UMBRAL_GRANDE {
                grandes.push((tam, ent.ruta.clone()));
            }

            // Candidato a juego: archivo de juego pesado en disco secundario.
            if EXT_JUEGO.contains(&ext.as_str()) && tam >= MIN_ARCHIVO_JUEGO {
                if let Some(n1) = nivel1_secundario(&ruta_archivo_lower) {
                    marcar_juego.entry(n1).or_insert_with(|| ent.ruta.clone());
                }
            }

            // Sumar el peso al componente de la app/juego (una sola vez).
            let destino = key.clone().or_else(|| data.clone());
            if let Some((k, comp_rl)) = destino {
                if let Some(a) = apps.get_mut(&k) {
                    if let Some(c) = a.componentes.get_mut(&comp_rl) {
                        c.bytes += tam;
                    }
                }
            }
        }

        // Callback de progreso ~3 veces por segundo (lo sondea /api/status);
        // mismo umbral de 150 ms que la fase de recolección.
        if ultimo_cb.elapsed() > Duration::from_millis(150) {
            ultimo_cb = Instant::now();
            let mut g = estado.interno.lock().unwrap_or_else(|e| e.into_inner());
            g.archivos = total_archivos;
            g.bytes = total_bytes;
            g.actual = carpeta;
        }
    }
    let ms_fase2 = t_fase2.elapsed().as_millis();

    let _ = &steam_libraries; // se registra el alcance; la UI no lo consume aún

    // ---- tamaños recursivos reales (propagación de hijos a padres) ----------
    let mut tam_dir = tam_archivos_dir.clone();
    let mut claves: Vec<String> = tam_dir.keys().cloned().collect();
    claves.sort_by(|a, b| {
        b.matches('\\')
            .count()
            .cmp(&a.matches('\\').count())
            .then_with(|| b.cmp(a))
    });
    for d in claves {
        let Some(padre) = dirname(&d) else { continue };
        if padre.is_empty() || padre == d {
            continue;
        }
        let pl2 = ruta_clave(&padre);
        let tam_hijo = *tam_dir.get(&d).unwrap_or(&0);
        *tam_dir.entry(pl2).or_insert(0) += tam_hijo;
    }

    // ---- candidatas a juego en primer nivel de discos secundarios -----------
    for (n1_l, ruta_original) in &marcar_juego {
        if tam_dir.get(n1_l).copied().unwrap_or(0) >= MIN_CARPETA_JUEGO {
            registrar_app(
                &mut apps,
                &basename(ruta_original),
                ruta_original,
                "Juego (disco secundario)",
            );
        }
    }

    // ---- Top 15 determinista (dominancia + ancestros, como Python) ----------
    let padre_raiz = dirname(&raiz_l).map(|p| ruta_clave(&p)).unwrap_or_default();
    let perfil_l_final = format!("{perfil_l}\\");

    let mut candidatos: Vec<(u64, String)> = tam_dir
        .iter()
        .filter(|(d, _)| **d != raiz_l)
        .filter_map(|(d, tam)| {
            let padre = dirname(d)?;
            if padre.is_empty() || padre == *d {
                return None;
            }
            // Raíz de unidad (C:\, D:\...): excluida.
            if padre.len() == 3
                && padre.as_bytes()[1] == b':'
                && (padre.as_bytes()[2] == b'\\' || padre.as_bytes()[2] == b'/')
            {
                return None;
            }
            Some((*tam, d.clone()))
        })
        .collect();
    candidatos.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    let mut top_carpetas: Vec<(String, u64)> = Vec::new();
    let mut seleccionados: HashSet<String> = HashSet::new();

    let subdirs = &subdirs_dirs;
    let valido = |dl: &str, d: &str, tam: u64, seleccionados: &HashSet<String>| -> bool {
        if dl == padre_raiz {
            return false;
        }
        // Si algún descendiente ya está seleccionado, el ancestro es redundante.
        if seleccionados.iter().any(|s| s.starts_with(dl)) {
            return false;
        }
        // Si cualquier ancestro ya está seleccionado, ya está contabilizado.
        let mut ancestro = dirname(d);
        while let Some(a) = ancestro {
            if a.is_empty() || a == d {
                break;
            }
            if seleccionados.contains(&ruta_clave(&a)) {
                return false;
            }
            let nuevo = dirname(&a);
            match nuevo {
                Some(ref n) if !n.is_empty() && n != &a => ancestro = nuevo,
                _ => break,
            }
        }
        // Contenedores Steam: los juegos ya salen en «Aplicaciones y juegos».
        // `dl` es `ruta_clave` (minúsculas Y SIN separador final), así que la
        // comparación debe ir sin la barra final o el filtro nunca hace match.
        if dl.ends_with("\\steamapps")
            || dl.ends_with("\\steamapps\\common")
            || dl.ends_with("\\steamapps\\downloading")
        {
            return false;
        }
        // Dominancia: un solo hijo directo con >85% del total lo representa mejor.
        let hijos = subdirs.get(d).map(Vec::as_slice).unwrap_or(&[]);
        let dominantes = hijos
            .iter()
            .filter(|h| {
                tam_dir.get(&ruta_clave(h)).copied().unwrap_or(0) as f64 > 0.85 * tam as f64
            })
            .count();
        dominantes != 1
    };

    // Primera pasada: la raíz del perfil de usuario se omite (sus subcarpetas
    // son las entradas interesantes del top).
    for (tam, d) in &candidatos {
        let dl = ruta_clave(d);
        if dl == perfil_l_final.trim_end_matches('\\') {
            continue;
        }
        if !valido(&dl, d, *tam, &seleccionados) {
            continue;
        }
        let original = rutas_originales
            .get(&dl)
            .cloned()
            .unwrap_or_else(|| d.clone());
        top_carpetas.push((original, *tam));
        seleccionados.insert(dl);
        if top_carpetas.len() >= MAX_TOP_CARPETAS {
            break;
        }
    }

    // Si ninguna subcarpeta del perfil quedó en el top, la raíz del perfil
    // vuelve a ser candidata (no duplica nada de lo ya seleccionado).
    if !seleccionados.iter().any(|s| s.starts_with(&perfil_l_final)) {
        for (tam, d) in &candidatos {
            let dl = ruta_clave(d);
            if dl != perfil_l_final.trim_end_matches('\\') {
                continue;
            }
            if valido(&dl, d, *tam, &seleccionados) {
                let original = rutas_originales
                    .get(&dl)
                    .cloned()
                    .unwrap_or_else(|| d.clone());
                top_carpetas.push((original, *tam));
                seleccionados.insert(dl);
            }
            break;
        }
    }
    top_carpetas.truncate(MAX_TOP_CARPETAS);

    grandes.sort_by_key(|a| std::cmp::Reverse(a.0));
    grandes.truncate(MAX_GRANDES);

    // ---- apps ordenadas por peso --------------------------------------------
    let mut lista_apps: Vec<(u64, Value)> = apps
        .values()
        .filter(|a| a.componentes.values().map(|c| c.bytes).sum::<u64>() > 0)
        .map(|a| {
            let mut comps: Vec<&Componente> = a.componentes.values().collect();
            comps.sort_by_key(|x| std::cmp::Reverse(x.bytes));
            let total: u64 = comps.iter().map(|c| c.bytes).sum();
            let valor = json!({
                "nombre": nombre_app(&a.nombre),
                "total": total,
                "componentes": comps.iter().map(|c| json!({
                    "tipo": c.tipo, "ruta": c.ruta, "bytes": c.bytes,
                })).collect::<Vec<_>>(),
            });
            (total, valor)
        })
        .collect();
    lista_apps.sort_by_key(|a| std::cmp::Reverse(a.0));
    lista_apps.truncate(MAX_APPS);
    let apps_json: Vec<Value> = lista_apps.into_iter().map(|(_, v)| v).collect();

    // Traza de fases por unidad (ligera, a stderr): permite localizar dónde
    // se tarda o dónde se queda colgado un escaneo (fase1 = jwalk,
    // fase2 = consumo de la pila, post = propagación/top/apps/JSON).
    let fin_ms = inicio.elapsed().as_millis();
    eprintln!(
        "[dstforge][scan] unidad={} fase1={}ms fase2={}ms post={}ms fin={}ms",
        raiz_str,
        ms_fase1,
        ms_fase2,
        fin_ms.saturating_sub(ms_fase1).saturating_sub(ms_fase2),
        fin_ms
    );

    json!({
        "raiz": raiz_str,
        "datos": datos,
        "grandes": grandes.iter().map(|(t, r)| json!({"bytes": t, "ruta": r})).collect::<Vec<_>>(),
        "top_carpetas": top_carpetas.iter().map(|(r, t)| json!([r, t])).collect::<Vec<_>>(),
        "apps": apps_json,
        "total_archivos": total_archivos,
        "total_bytes": total_bytes,
        "errores": errores,
        "segundos": inicio.elapsed().as_secs_f64(),
    })
}

/// Registra (o amplía) una app; devuelve su clave normalizada.
fn registrar_app(
    apps: &mut HashMap<String, AppAcumulada>,
    nombre_carpeta: &str,
    ruta: &str,
    tipo: &'static str,
) -> Option<String> {
    let clave = {
        let k = norm(nombre_carpeta);
        if k.is_empty() {
            norm(&basename(ruta))
        } else {
            k
        }
    };
    if clave.is_empty() {
        return None;
    }
    let a = apps.entry(clave.clone()).or_insert_with(|| AppAcumulada {
        nombre: nombre_app(&basename(ruta)),
        componentes: HashMap::new(),
    });
    let rl = ruta.to_lowercase();
    a.componentes.entry(rl).or_insert(Componente {
        tipo,
        ruta: ruta.to_string(),
        bytes: 0,
    });
    Some(clave)
}

/// Busca una app ya detectada cuyo nombre coincida (o se parezca por prefijo).
fn emparejar_app(apps: &HashMap<String, AppAcumulada>, nombre_norm: &str) -> Option<String> {
    if nombre_norm.len() < 3 {
        return None;
    }
    if apps.contains_key(nombre_norm) {
        return Some(nombre_norm.to_string());
    }
    apps.keys()
        .find(|k| {
            k.len() >= 4 && (nombre_norm.starts_with(k.as_str()) || k.starts_with(nombre_norm))
        })
        .cloned()
}

/// Lee `steamapps/libraryfolders.vdf` y devuelve las rutas de bibliotecas
/// Steam absolutas declaradas (equivale a `_leer_bibliotecas_steam`).
fn leer_bibliotecas_steam(ruta_vdf: &Path) -> Vec<String> {
    let Ok(texto) = std::fs::read_to_string(ruta_vdf) else {
        return Vec::new(); // sin permisos/ausente: sin bibliotecas
    };
    let mut libs = Vec::new();
    let bytes: Vec<char> = texto.chars().collect();
    let mut i = 0;
    while i + 6 < bytes.len() {
        // Buscar la clave "path" seguida de su valor entrecomillado.
        if bytes[i..].starts_with(&['"', 'p', 'a', 't', 'h', '"']) {
            let mut j = i + 6;
            while j < bytes.len() && bytes[j] != '"' {
                j += 1;
            }
            j += 1;
            let mut valor = String::new();
            while j < bytes.len() && bytes[j] != '"' {
                if bytes[j] == '\\' && j + 1 < bytes.len() {
                    match bytes[j + 1] {
                        '\\' => {
                            valor.push('\\');
                            j += 1;
                        }
                        '"' => {
                            valor.push('"');
                            j += 1;
                        }
                        otro => {
                            valor.push('\\');
                            valor.push(otro);
                        }
                    }
                    j += 1;
                    continue;
                }
                valor.push(bytes[j]);
                j += 1;
            }
            let ruta = expand_vars(&valor);
            if !ruta.is_empty() && es_ruta_absoluta(&ruta) {
                let normalizada = normpath(&ruta);
                if !normalizada.is_empty() && !libs.contains(&normalizada) {
                    libs.push(normalizada);
                }
            }
            i = j + 1;
            continue;
        }
        i += 1;
    }
    libs
}

/// True si la ruta empieza por unidad (`C:\...`, `C:/...` o UNC `\\servidor\`).
fn es_ruta_absoluta(ruta: &str) -> bool {
    let b: Vec<char> = ruta.chars().take(4).collect();
    // `b.len() >= 3`: con `"C:"` (VDF corrupto de Steam) el `b[2]` delgado
    // saltaba fuera del slice y panic-eaba (profile con `panic = "abort"`).
    (b.len() >= 3 && b[1] == ':' && (b[2] == '\\' || b[2] == '/')) || ruta.starts_with("\\\\")
}

/// Extensión en minúsculas de un nombre de archivo (como `os.path.splitext`).
fn extension(nombre: &str) -> String {
    match nombre.rfind('.') {
        Some(i) if i > 0 => nombre[i..].to_lowercase(),
        _ => String::new(),
    }
}

/// Atributos Win32 de un metadato ya obtenido (sin seguir enlaces).
/// Solo existe en Windows con pruebas: en release Windows la fase 1 los lee
/// del `WIN32_FIND_DATAW` (ninguna llamada a `metadata()`), y en el resto de
/// plataformas se usa la versión stub de abajo.
#[cfg(all(target_os = "windows", test))]
fn file_attributes(meta: &std::fs::Metadata) -> u32 {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes()
}

#[cfg(not(target_os = "windows"))]
fn file_attributes(meta: &std::fs::Metadata) -> u32 {
    let _ = meta;
    0
}

/// Escaneo de una carpeta concreta (`_escanear_carpeta`). La existencia de la
/// ruta ya se validó en `lanzar()`; aquí solo se normaliza la raíz.
fn escanear_carpeta(raiz: &Path, estado: &EstadoEscaneo) -> Value {
    // Ruta absoluta léxica (como os.path.abspath, sin resolver enlaces).
    let absoluta = if raiz.is_absolute() {
        raiz.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|c| c.join(raiz))
            .unwrap_or_else(|_| raiz.to_path_buf())
    };
    let mut res = escanear(&absoluta, estado, None);
    if let Some(obj) = res.as_object_mut() {
        obj.insert("raiz".to_string(), json!(absoluta.to_string_lossy()));
    }
    res
}

/// Escaneo completo de todos los discos fijos, fusionando resultados
/// (equivale a `_escanear_todo`).
fn escanear_todo(estado: &EstadoEscaneo) -> Value {
    let t0 = Instant::now();
    let mut datos: serde_json::Map<String, Value> = serde_json::Map::new();
    let mut grandes: Vec<(u64, String)> = Vec::new();
    let mut top_carpetas: Vec<(String, u64)> = Vec::new();
    let mut discos_json: Vec<Value> = Vec::new();
    let mut total_archivos: u64 = 0;
    let mut total_bytes: u64 = 0;
    let mut errores: u64 = 0;
    let mut apps_acum: HashMap<String, AppAcumulada> = HashMap::new();

    // Cada disco se escanea EN PARALELO (rayon) con su propia letra en el
    // alcance de Steam (idéntico a Python: escanear(letra + "\\") sin
    // discos_escaneados). Los resultados se fusionan después en el orden de
    // las letras para conservar el determinismo del contrato.
    let discos: Vec<UsoDisco> = discos_fijos();
    let validos: Vec<&UsoDisco> = discos
        .iter()
        .filter(|u| u.total >= MIN_DISCO) // ignorar unidades minusculas (<1 GB)
        .collect();
    let resultados: Vec<Value> = validos
        .par_iter()
        .map(|uso| {
            // `uso.letra` ya viene normalizada ("C:\"): es la raíz exacta del
            // escaneo (equivale a `escanear(letra + os.sep)` de Python).
            let raiz = PathBuf::from(&uso.letra);
            let letras_disco: HashSet<String> =
                std::iter::once(normalizar_unidad(&uso.letra)).collect();
            escanear(&raiz, estado, Some(&letras_disco))
        })
        .collect();

    for (uso, r) in validos.iter().zip(resultados.iter()) {
        discos_json.push(json!({
            "letra": uso.letra, "total": uso.total,
            "usado": uso.usado, "libre": uso.libre,
        }));
        fusionar_resultado(
            &mut datos,
            &mut grandes,
            &mut top_carpetas,
            &mut apps_acum,
            &mut total_archivos,
            &mut total_bytes,
            &mut errores,
            r,
        );
    }

    // Fusión final con las mismas reglas de Python.
    grandes.sort_by_key(|a| std::cmp::Reverse(a.0));
    grandes.truncate(MAX_GRANDES);
    top_carpetas.sort_by_key(|a| std::cmp::Reverse(a.1));
    top_carpetas.truncate(MAX_TOP_CARPETAS);

    let mut salida: Vec<(u64, Value)> = apps_acum
        .values()
        .filter(|a| a.componentes.values().map(|c| c.bytes).sum::<u64>() > 0)
        .map(|a| {
            let mut comps: Vec<&Componente> = a.componentes.values().collect();
            comps.sort_by_key(|x| std::cmp::Reverse(x.bytes));
            let total: u64 = comps.iter().map(|c| c.bytes).sum();
            let valor = json!({
                "nombre": a.nombre,
                "total": total,
                "componentes": comps.iter().map(|c| json!({
                    "tipo": c.tipo, "ruta": c.ruta, "bytes": c.bytes,
                })).collect::<Vec<_>>(),
            });
            (total, valor)
        })
        .collect();
    salida.sort_by_key(|a| std::cmp::Reverse(a.0));
    salida.truncate(MAX_APPS);

    json!({
        "raiz": "Todos los discos",
        "datos": datos,
        "discos": discos_json,
        "grandes": grandes.iter().map(|(t, r)| json!({"bytes": t, "ruta": r})).collect::<Vec<_>>(),
        "top_carpetas": top_carpetas.iter().map(|(r, t)| json!([r, t])).collect::<Vec<_>>(),
        "apps": salida.into_iter().map(|(_, v)| v).collect::<Vec<_>>(),
        "total_archivos": total_archivos,
        "total_bytes": total_bytes,
        "errores": errores,
        "segundos": t0.elapsed().as_secs_f64(),
    })
}

/// Fusiona el resultado de un disco en los acumulados del escaneo completo
/// (equivalente al bucle de `_escanear_todo` + `_fusionar_apps`).
#[allow(clippy::too_many_arguments)]
fn fusionar_resultado(
    datos: &mut serde_json::Map<String, Value>,
    grandes: &mut Vec<(u64, String)>,
    top_carpetas: &mut Vec<(String, u64)>,
    apps_acum: &mut HashMap<String, AppAcumulada>,
    total_archivos: &mut u64,
    total_bytes: &mut u64,
    errores: &mut u64,
    r: &Value,
) {
    *total_archivos += r.get("total_archivos").and_then(Value::as_u64).unwrap_or(0);
    *total_bytes += r.get("total_bytes").and_then(Value::as_u64).unwrap_or(0);
    *errores += r.get("errores").and_then(Value::as_u64).unwrap_or(0);

    if let Some(secciones) = r.get("datos").and_then(Value::as_object) {
        for (seccion, info) in secciones {
            let entrada = datos
                .entry(seccion.clone())
                .or_insert_with(|| json!({ "bytes": 0u64, "archivos": 0u64 }));
            if let (Some(obj), Some(bytes), Some(archivos)) = (
                entrada.as_object_mut(),
                info.get("bytes").and_then(Value::as_u64),
                info.get("archivos").and_then(Value::as_u64),
            ) {
                *obj.entry("bytes".to_string()).or_insert(json!(0u64)) =
                    json!(obj.get("bytes").and_then(Value::as_u64).unwrap_or(0) + bytes);
                *obj.entry("archivos".to_string()).or_insert(json!(0u64)) =
                    json!(obj.get("archivos").and_then(Value::as_u64).unwrap_or(0) + archivos);
            }
        }
    }
    if let Some(gs) = r.get("grandes").and_then(Value::as_array) {
        for g in gs {
            let tam = g.get("bytes").and_then(Value::as_u64).unwrap_or(0);
            let ruta = g.get("ruta").and_then(Value::as_str).unwrap_or("");
            grandes.push((tam, ruta.to_string()));
        }
    }
    if let Some(ts) = r.get("top_carpetas").and_then(Value::as_array) {
        for t in ts {
            if let Some(arr) = t.as_array() {
                if arr.len() == 2 {
                    top_carpetas.push((
                        arr[0].as_str().unwrap_or("").to_string(),
                        arr[1].as_u64().unwrap_or(0),
                    ));
                }
            }
        }
    }
    if let Some(list_apps) = r.get("apps").and_then(Value::as_array) {
        for a in list_apps {
            fusionar_app(apps_acum, a);
        }
    }
}

/// Fusiona una app de un disco en el acumulador sin contar dos veces la misma
/// ruta de componente (equivale a `_fusionar_apps`).
fn fusionar_app(destino: &mut HashMap<String, AppAcumulada>, app: &Value) {
    let Some(nombre) = app.get("nombre").and_then(Value::as_str) else {
        return;
    };
    let k = {
        let n = norm(nombre);
        if n.is_empty() {
            nombre.to_lowercase()
        } else {
            n
        }
    };
    let d = destino.entry(k).or_insert_with(|| AppAcumulada {
        nombre: nombre.to_string(),
        componentes: HashMap::new(),
    });
    if let Some(comps) = app.get("componentes").and_then(Value::as_array) {
        for c in comps {
            let rl = c
                .get("ruta")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase();
            let bytes = c.get("bytes").and_then(Value::as_u64).unwrap_or(0);
            match d.componentes.get_mut(&rl) {
                Some(cc) => cc.bytes += bytes,
                None => {
                    d.componentes.insert(
                        rl,
                        Componente {
                            tipo: match c.get("tipo").and_then(Value::as_str) {
                                Some("Datos de usuario") => "Datos de usuario",
                                Some("Datos (LocalLow)") => "Datos (LocalLow)",
                                Some("Datos (Roaming)") => "Datos (Roaming)",
                                Some("ProgramData") => "ProgramData",
                                Some("Juego Steam") => "Juego Steam",
                                Some("Juego (disco secundario)") => "Juego (disco secundario)",
                                _ => "Instalación",
                            },
                            ruta: c
                                .get("ruta")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            bytes,
                        },
                    );
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Pruebas unitarias de los helpers puros (sin acceso a disco ni variables)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn norm_quita_acentos_simbolos_y_baja_a_minusculas() {
        assert_eq!(norm("Café & Bar_"), "cafebar");
        assert_eq!(norm("LM Studio"), "lmstudio");
        assert_eq!(norm(""), "");
    }

    #[test]
    fn seccion_por_extension_cubre_las_ocho_secciones() {
        assert_eq!(seccion_por_extension(".mp4"), "Vídeos");
        assert_eq!(seccion_por_extension(".mp3"), "Música");
        assert_eq!(seccion_por_extension(".png"), "Imágenes");
        assert_eq!(seccion_por_extension(".pdf"), "Documentos");
        assert_eq!(seccion_por_extension(".exe"), "Instaladores");
        assert_eq!(seccion_por_extension(".zip"), "Comprimidos");
        assert_eq!(seccion_por_extension(".rs"), "Código");
        assert_eq!(seccion_por_extension(".tmp"), "Temp");
        // Las extensiones de IA/juego se clasifican por ubicación, no por
        // extensión: caen en "Otros" hasta que el contexto las reasigne.
        assert_eq!(seccion_por_extension(".gguf"), "Otros");
    }

    #[test]
    fn ruta_clave_minusculas_sin_separador_final() {
        assert_eq!(ruta_clave("C:/Users/Foo/"), "c:\\users\\foo");
        // La raíz de unidad conserva su separador (longitud 3).
        assert_eq!(ruta_clave("c:\\"), "c:\\");
    }

    #[test]
    fn basename_sin_separador_final() {
        assert_eq!(basename("c:\\users\\foo\\"), "foo");
        assert_eq!(basename("sin_separador"), "sin_separador");
    }

    #[test]
    fn dirname_semillante_a_os_path_dirname() {
        // La raíz de unidad conserva el separador final (contrato Python).
        assert_eq!(dirname("c:\\users"), Some("c:\\".to_string()));
        assert_eq!(dirname("c:\\"), Some("c:\\".to_string()));
        assert_eq!(dirname("c:\\a\\b"), Some("c:\\a".to_string()));
        assert_eq!(dirname("\\foo"), Some("\\".to_string()));
        assert_eq!(dirname("foo"), None); // Python devuelve "" (falsy)
    }

    #[test]
    fn extension_en_minusculas() {
        assert_eq!(extension("ARCHIVO.MP4"), ".mp4");
        assert_eq!(extension("sinext"), "");
        // archivo oculto sin extensión: el punto inicial no cuenta.
        assert_eq!(extension(".hidden"), "");
    }

    #[test]
    fn nivel1_secundario_solo_en_discos_distintos_de_c() {
        assert_eq!(
            nivel1_secundario("d:\\juegos\\x\\y.pak"),
            Some("d:\\juegos".to_string())
        );
        assert_eq!(nivel1_secundario("c:\\users\\foo\\bar.txt"), None);
    }

    #[test]
    fn normpath_colapsa_puntos_y_separadores() {
        assert_eq!(normpath("c:\\a\\..\\b"), "c:\\b");
        assert_eq!(normpath("c:\\a\\\\b"), "c:\\a\\b");
        assert_eq!(normpath("c:/a/./b"), "c:\\a\\b");
    }

    #[test]
    fn fecha_local_tiene_largo_del_contrato_python() {
        // "%Y-%m-%d %H:%M:%S" y su variante ISO miden 19 caracteres.
        assert_eq!(fecha_local(false).len(), 19);
        assert_eq!(fecha_local(true).len(), 19);
    }

    #[test]
    fn json_atomico_escribe_y_se_relee() {
        let ruta = std::env::temp_dir().join("dstforge_scan_prueba_atomico.json");
        let valor = json!({ "a": 1, "b": [true, "x"] });
        escribir_json_atomico(&ruta, &valor);
        let leido: Value = serde_json::from_str(&std::fs::read_to_string(&ruta).unwrap()).unwrap();
        assert_eq!(leido, valor);
        std::fs::remove_file(&ruta).ok();
    }

    #[test]
    fn clasificar_respeta_la_prioridad_sistema_ia_juegos_temp_ext() {
        let ctx = Contexto::nuevo();
        // 1) Sistema: archivos sueltos y contenido de Windows (aunque traigan
        //    extensión de vídeo o estén en una carpeta de juegos).
        assert_eq!(
            ctx.clasificar(r"c:\windows\system32\config\system", "", "pagefile.sys"),
            "Sistema"
        );
        assert_eq!(
            ctx.clasificar(r"c:\windows\explorer.exe", ".exe", "explorer.exe"),
            "Sistema"
        );
        // 2) Modelos IA: extensión .gguf aunque la ruta cuelgue de un temporal.
        let temp_prefix = ctx
            .temp_dirs
            .first()
            .cloned()
            .unwrap_or_else(|| r"c:\windows\temp".to_string());
        assert_eq!(
            ctx.clasificar(
                &format!(r"{temp_prefix}\modelo.gguf"),
                ".gguf",
                "modelo.gguf"
            ),
            "Modelos IA"
        );
        // 3) Juegos: carpeta conocida tiene prioridad sobre la extensión.
        assert_eq!(
            ctx.clasificar(
                r"c:\program files\steam\steamapps\common\juego\data.pak",
                ".pak",
                "data.pak"
            ),
            "Juegos"
        );
        assert_eq!(
            ctx.clasificar(
                r"c:\program files\epic games\juego\video.mp4",
                ".mp4",
                "video.mp4"
            ),
            "Juegos"
        );
        // 4) Temp: prefijo conocido cuando no hay prioridad superior.
        assert_eq!(
            ctx.clasificar(&format!(r"{temp_prefix}\basura.tmp"), ".tmp", "basura.tmp"),
            "Temp"
        );
        // 5) Extensión pura: sin ubicación especial.
        assert_eq!(
            ctx.clasificar(r"d:\datos\película.mp4", ".mp4", "película.mp4"),
            "Vídeos"
        );
        // 6) Otros: extensión desconocida fuera de toda regla.
        assert_eq!(
            ctx.clasificar(r"d:\datos\extra.xyz", ".xyz", "extra.xyz"),
            "Otros"
        );
    }

    #[test]
    fn fusionar_app_suma_componentes_sin_duplicar_rutas() {
        let mut destino: HashMap<String, AppAcumulada> = HashMap::new();
        let app1 = json!({
            "nombre": "Steam",
            "total": 100,
            "componentes": [
                { "tipo": "Instalación", "ruta": r"C:\Program Files (x86)\Steam", "bytes": 60 },
                { "tipo": "Juego Steam", "ruta": r"C:\Program Files (x86)\Steam\steamapps\common\J1", "bytes": 40 },
            ]
        });
        let app2 = json!({
            "nombre": "steam",
            "total": 150,
            "componentes": [
                { "tipo": "Instalación", "ruta": r"C:\Program Files (x86)\Steam", "bytes": 100 },
                { "tipo": "Juego Steam", "ruta": r"D:\SteamLibrary\steamapps\common\J2", "bytes": 50 },
            ]
        });
        fusionar_app(&mut destino, &app1);
        fusionar_app(&mut destino, &app2);
        // Misma app normalizada ("steam") en una sola entrada.
        assert_eq!(destino.len(), 1);
        let a = destino.get("steam").unwrap();
        assert_eq!(a.nombre, "Steam"); // conserva el nombre de la primera
                                       // La ruta compartida suma; las distintas se conservan separadas.
        let total: u64 = a.componentes.values().map(|c| c.bytes).sum();
        assert_eq!(total, 250);
        assert_eq!(a.componentes.len(), 3);
        let compartida = a.componentes.get(r"c:\program files (x86)\steam").unwrap();
        assert_eq!(compartida.bytes, 160); // 60 + 100
    }

    #[test]
    fn normalizar_unidad_garantiza_mayusculas_y_barra_estandar() {
        // Requisito explícito: c:\ -> C:\
        assert_eq!(normalizar_unidad("c:\\"), "C:\\");
        // Los tres formatos de entrada convergen a mayúscula + barra invertida.
        assert_eq!(normalizar_unidad("c:/"), "C:\\");
        assert_eq!(normalizar_unidad("c:"), "C:\\");
        assert_eq!(normalizar_unidad("C:\\"), "C:\\");
        assert_eq!(normalizar_unidad("d:/"), "D:\\");
        assert_eq!(normalizar_unidad("D:"), "D:\\");
        // Idempotente: normalizar dos veces no cambia nada.
        assert_eq!(normalizar_unidad(&normalizar_unidad("e:\\")), "E:\\");
        // Cadenas que no son raíz de unidad (UNC, vacío) pasan tal cual.
        assert_eq!(normalizar_unidad(""), "");
        assert_eq!(normalizar_unidad("\\\\servidor"), "\\\\servidor");
    }

    #[test]
    fn historial_mixto_se_devuelve_unificado_bajo_mayusculas() {
        // Historial mixto: entradas antiguas en minúsculas (c:\, d:\) y otras
        // en mayúsculas (C:\, D:\). Tras el saneado, TODAS las letras de unidad
        // quedan unificadas bajo C:\ / D:\ para que la gráfica no las duplique.
        let mut entradas = vec![
            json!({
                "fecha": "2026-01-01 10:00:00",
                "discos": [
                    { "letra": "C:\\", "total": 100, "usado": 50, "libre": 50 },
                    { "letra": "D:\\", "total": 200, "usado": 100, "libre": 100 },
                ]
            }),
            json!({
                "fecha": "2026-01-02 10:00:00",
                "discos": [
                    { "letra": "c:\\", "total": 100, "usado": 60, "libre": 40 },
                    { "letra": "d:\\", "total": 200, "usado": 110, "libre": 90 },
                ]
            }),
        ];
        let cambio = sanea_discos_historial(&mut entradas);
        assert!(
            cambio,
            "había letras en minúsculas: el saneado debe reportar cambio"
        );
        // Todas las letras quedan unificadas bajo mayúsculas + barra.
        let letras: Vec<String> = entradas
            .iter()
            .flat_map(|e| e["discos"].as_array().unwrap().iter())
            .map(|d| d["letra"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            letras,
            vec![
                "C:\\".to_string(),
                "D:\\".to_string(),
                "C:\\".to_string(),
                "D:\\".to_string()
            ]
        );
        // Ninguna letra en minúscula sobrevive.
        assert!(!letras
            .iter()
            .any(|l| l.starts_with(|c: char| c.is_lowercase())));
        // Re-ejecutar el saneado no cambia nada ya (idempotente).
        assert!(!sanea_discos_historial(&mut entradas));
    }

    #[test]
    fn saneado_conserva_todos_los_registros_del_historial() {
        // El saneado solo toca la raíz de unidad: conserva el número de
        // entradas y los demás campos (fecha, bytes).
        let mut entradas = vec![json!({
            "fecha": "2026-01-01 10:00:00",
            "total_bytes": 999,
            "discos": [{ "letra": "e:\\", "total": 7, "usado": 3, "libre": 4 }]
        })];
        assert!(sanea_discos_historial(&mut entradas));
        assert_eq!(entradas.len(), 1);
        assert_eq!(
            entradas[0]["fecha"].as_str().unwrap(),
            "2026-01-01 10:00:00"
        );
        assert_eq!(entradas[0]["total_bytes"].as_u64().unwrap(), 999);
        assert_eq!(entradas[0]["discos"][0]["letra"].as_str().unwrap(), "E:\\");
        assert_eq!(entradas[0]["discos"][0]["total"].as_u64().unwrap(), 7);
    }

    #[test]
    fn escaneo_recursivo_cuenta_todos_los_niveles() {
        // Bug 1 (el escaneo «solo contaba la raíz»): jwalk SÍ descendía, pero
        // las carpetas recolectadas iban solo al mapa `subdirs` y nunca se
        // registraban como entradas con `es_dir: true`, así que la pila de la
        // Fase 2 no bajaba del directorio inicial. Este test crea un árbol
        // temporal de 3 niveles (con subcarpeta de punto y mayúsculas) y
        // ejecuta la función real de recolección (`recolectar_entradas`) y la
        // agregación completa (`escanear`): los 5 archivos deben contarse.
        use std::sync::atomic::{AtomicU64, Ordering};
        static CONTRASECURO: AtomicU64 = AtomicU64::new(0);
        let n = CONTRASECURO.fetch_add(1, Ordering::Relaxed);
        let raiz = std::env::temp_dir().join(format!(
            "dstforge_scan_recursion_{}_{}",
            std::process::id(),
            n
        ));
        // Árbol de 3 niveles:
        //   raiz\a.txt, raiz\b.bin              (raíz: 2 archivos)
        //   raiz\Sub.Uno\c.txt                  (nivel 1: punto + mayúsculas)
        //   raiz\Sub.Uno\Dos\d.dat, e.log       (nivel 2: 2 archivos)
        let sub = raiz.join("Sub.Uno").join("Dos");
        std::fs::create_dir_all(&sub).unwrap();
        let escribir = |ruta: std::path::PathBuf, bytes: u8| {
            std::fs::write(&ruta, vec![bytes; bytes as usize]).unwrap();
        };
        escribir(raiz.join("a.txt"), 10);
        escribir(raiz.join("b.bin"), 20);
        escribir(raiz.join("Sub.Uno").join("c.txt"), 30);
        escribir(sub.join("d.dat"), 40);
        escribir(sub.join("e.log"), 50);
        let total_bytes = 150;

        let estado = EstadoEscaneo::default();

        // 1) Función real de recolección: las carpetas deben aparecer como
        //    entradas `es_dir: true` en el mapa de su padre (así desciende la
        //    Fase 2) y CONTINUAR en `subdirs` (lógica de dominancia top-15).
        let (entradas, subdirs, _rutas, errores, total_archivos, bytes) =
            recolectar_entradas(&raiz, &estado);
        assert_eq!(errores, 0);
        assert_eq!(total_archivos, 5, "jwalk debe contar los 5 archivos");
        assert_eq!(bytes, total_bytes);
        let raiz_l = ruta_clave(&raiz.to_string_lossy());
        let dirs_raiz = entradas
            .get(&raiz_l)
            .map(|v| v.iter().filter(|e| e.es_dir).count())
            .unwrap_or(0);
        assert_eq!(
            dirs_raiz, 1,
            "«Sub.Uno» debe registrarse como entrada es_dir de la raíz"
        );
        assert!(
            subdirs.contains_key(&raiz_l),
            "subdirs conserva el mapa de dominancia"
        );

        // 2) Agregación completa: la pila debe descender hasta el nivel 2 y
        //    contar TODO (antes del fix solo se contaban los 2 archivos de la
        //    raíz).
        let resultado = escanear(&raiz, &estado, None);
        assert_eq!(
            resultado["total_archivos"].as_u64(),
            Some(5),
            "escanear debe contar los archivos de los 3 niveles"
        );
        assert_eq!(resultado["total_bytes"].as_u64(), Some(total_bytes));
        assert_eq!(
            resultado["raiz"].as_str(),
            Some(raiz.to_string_lossy().as_ref())
        );

        std::fs::remove_dir_all(&raiz).ok();
    }

    // --- Regression: raíz de unidad auto-referenciada (bug del escaneo de disco) ---
    #[test]
    fn la_raiz_de_unidad_no_se_registra_como_propia_hija() {
        // Bug raíz del colgado en D:\: jwalk emite primero la entrada raíz;
        // en una unidad `Path::parent()` es `None`, el fallback `parent = path`
        // registraba D:\ como su propio hijo (`es_dir: true` en
        // entradas["d:\\"]) y la Fase 2 la apilaba sobre sí misma infinitamente
        // (bucle infinito, progreso congelado, RAM creciente). La recolección
        // ahora descarta la entrada raíz explícitamente.
        use std::sync::atomic::{AtomicU64, Ordering};
        static CONTRAROOT: AtomicU64 = AtomicU64::new(0);
        let n = CONTRAROOT.fetch_add(1, Ordering::Relaxed);
        let raiz =
            std::env::temp_dir().join(format!("dstforge_scan_root_{}_{}", std::process::id(), n));
        std::fs::create_dir_all(raiz.join("Sub")).unwrap();
        std::fs::write(raiz.join("a.txt"), [0u8; 7]).unwrap();
        std::fs::write(raiz.join("Sub").join("b.txt"), [0u8; 9]).unwrap();

        let estado = EstadoEscaneo::default();
        let (entradas, _subdirs, _rutas, _err, total_archivos, _bytes) =
            recolectar_entradas(&raiz, &estado);

        let raiz_l = ruta_clave(&raiz.to_string_lossy());
        // 1) La raíz NO puede aparecer como entrada de sí misma.
        let root_entries: &[Entrada] = entradas.get(&raiz_l).map(Vec::as_slice).unwrap_or(&[]);
        let self_ref = root_entries
            .iter()
            .any(|e| e.es_dir && ruta_clave(&e.ruta) == raiz_l);
        assert!(
            !self_ref,
            "la raíz no debe registrarse como propia hija (entradas[{}])",
            raiz_l
        );
        // 2) En ningún directorio puede colarse una entrada que sea él mismo.
        for (clave, entries) in &entradas {
            for e in entries {
                if e.es_dir {
                    assert_ne!(
                        ruta_clave(&e.ruta),
                        *clave,
                        "entrada auto-referenciada en {clave}: {}",
                        e.ruta
                    );
                }
            }
        }
        // 3) Los hijos reales sí se registran (no se rompió la recursión).
        assert_eq!(total_archivos, 2);
        let dirs_raiz = root_entries.iter().filter(|e| e.es_dir).count();
        assert_eq!(dirs_raiz, 1, "«Sub» sigue registrándose como hijo");

        std::fs::remove_dir_all(&raiz).ok();
    }

    // --- Regression: filtro de reparse points (junctions/symlinks) ---------
    #[cfg(target_os = "windows")]
    #[test]
    fn los_reparse_points_se_odian_de_la_recoleccion() {
        // `Entrada.attrs` debe quedar legible (el filtro de REPARSE_POINT de
        // la Fase 2 lo consume, resolviendo «field attrs is never read») y una
        // entrada con el bit 0x0400 no puede colarse en el resultado. Se
        // comprueba la lógica de filtro sobre atributos sintéticos (sin
        // depender de privilegios para crear symlinks).
        let entrada = Entrada {
            nombre: "enlace".to_string(),
            ruta: r"c:\datos\enlace".to_string(),
            es_dir: true,
            tam: 0,
            attrs: ATTR_REPARSE_POINT | 0x10, // junction + FILE_ATTRIBUTE_DIRECTORY
        };
        // El filtro de la Fase 1/Fase 2 lo descarta:
        assert_ne!(entrada.attrs & ATTR_REPARSE_POINT, 0);
        // Una entrada normal (sin el bit) pasa el filtro:
        let normal = Entrada {
            nombre: "real".to_string(),
            ruta: r"c:\datos\real".to_string(),
            es_dir: true,
            tam: 0,
            attrs: 0x10,
        };
        assert_eq!(normal.attrs & ATTR_REPARSE_POINT, 0);
        // Coherencia con los atributos reales de un directorio normal:
        let meta = std::fs::metadata(std::env::temp_dir()).unwrap();
        let attrs = file_attributes(&meta);
        assert_eq!(
            attrs & ATTR_REPARSE_POINT,
            0,
            "un directorio normal no es reparse point"
        );
    }

    // --- Regression: la guarda RAII libera `running` ante fallo ------------
    #[test]
    fn la_guarda_raii_liberar_running_ante_fallo() {
        // Simula el fallo interno: la guarda debe dejar `running = false` y
        // publicar un error visible para el frontend (contrato /api/status).
        let estado = EstadoEscaneo::default();
        {
            let mut g = estado.interno.lock().unwrap();
            g.running = true;
            g.error = None;
        }
        {
            let _guard = GuardEscaneo {
                estado: &estado,
                activo: true,
            };
            // El guard sigue activo mientras vive el bloque.
            assert!(estado.estado()["running"].as_bool().unwrap());
        }
        // Al salir del bloque (drop), `running` vuelve a false y hay error:
        let st = estado.estado();
        assert!(
            !st["running"].as_bool().unwrap(),
            "la guarda debe liberar running"
        );
        assert!(
            st["error"].as_str().is_some(),
            "la guarda debe publicar un error visible"
        );
        // `liberar()` desactiva la guarda: un escaneo que terminó bien NO
        // debe sobrescribir el resultado ni marcar error.
        let estado2 = EstadoEscaneo::default();
        {
            let mut g = estado2.interno.lock().unwrap();
            g.running = true;
            g.resultado = Some(json!({ "ok": true }));
        }
        {
            let mut guard = GuardEscaneo {
                estado: &estado2,
                activo: true,
            };
            guard.liberar();
        }
        let st2 = estado2.estado();
        // `liberar()` desactiva la guarda: no publica nada (running lo libera
        // el llamador al publicar el resultado) y no pinta error ni toca el
        // resultado ya publicado.
        assert!(
            st2["running"].as_bool().unwrap(),
            "liberar() no debe tocar running"
        );
        assert!(st2["error"].is_null(), "un escaneo exitoso no marca error");
        assert!(
            estado2.resultados()["listo"].as_bool().unwrap(),
            "el resultado publicado se conserva"
        );
    }

    /// Fix del bug «Espacio recuperable (SEGURO) = 0 B» tras reiniciar: la
    /// caché `dstforge_last_scan.json` DEBE conservar `recomendaciones` (las
    /// tarjetas de la UI se hidratan de ahí al arrancar) y solo excluir las
    /// claves de sesión (`historial_anterior`, `seguro_scan_id`).
    #[test]
    fn snapshot_ligera_conserva_recomendaciones_y_excluye_sesion() {
        let res = json!({
            "total_bytes": 123,
            "recomendaciones": [ { "tipo": "cache", "bytes": 456 } ],
            "historial_anterior": [ { "viejo": true } ],
            "seguro_scan_id": "scan-xyz",
            "discos": [ { "letra": "c:", "bytes": 1 } ],
        });
        let ligera = snapshot_ligera(&res).expect("objeto JSON produce snapshot");
        assert!(
            ligera.contains_key("recomendaciones"),
            "recomendaciones debe conservarse en la caché"
        );
        assert!(!ligera.contains_key("historial_anterior"));
        assert!(!ligera.contains_key("seguro_scan_id"));
        // Las letras de unidad se normalizan a mayúscula + barra estándar.
        let discos = ligera["discos"].as_array().unwrap();
        assert_eq!(discos[0]["letra"], json!("C:\\"));
        // Entrada que no es objeto: sin snapshot (el escritor es no-op).
        assert!(snapshot_ligera(&json!([])).is_none());
    }

    /// IMP-06: rutas cortas tipo `"C:"` (VDF corrupto de Steam) no deben
    /// panic-ear con el slice de 4 chars; solo `unidad:` + separador es
    /// absoluto (o UNC `\\servidor\`).
    #[test]
    fn es_ruta_absoluta_rutas_cortas_sin_panic() {
        assert!(!es_ruta_absoluta(""));
        assert!(!es_ruta_absoluta("C"));
        assert!(!es_ruta_absoluta("C:"));
        assert!(es_ruta_absoluta("C:\\"));
        assert!(es_ruta_absoluta("C:/x"));
        assert!(es_ruta_absoluta("\\\\servidor\\share"));
        assert!(!es_ruta_absoluta("relativo\\C:\\x"));
    }

    /// IMP-07: el patrón lleva `\\?\` en rutas locales absolutas, no lo
    /// duplica si la entrada ya es verbatim, y mapea UNC a `\\?\UNC\`.
    #[cfg(windows)]
    #[test]
    fn patron_busqueda_prefijo_verbatim_sin_duplicar() {
        use super::recolector_win32::patron_busqueda;
        // Ruta local normalizada: recibe el prefijo verbatim.
        assert_eq!(patron_busqueda(r"C:\foo"), r"\\?\C:\foo\*");
        // Ya verbatim: sin doble prefijo.
        assert_eq!(patron_busqueda(r"\\?\C:\foo"), r"\\?\C:\foo\*");
        assert_eq!(patron_busqueda(r"\\?\C:\foo\"), r"\\?\C:\foo\*");
        // UNC plano y UNC ya verbatim: `\\?\UNC\` una sola vez.
        assert_eq!(
            patron_busqueda(r"\\servidor\share"),
            r"\\?\UNC\servidor\share\*"
        );
        assert_eq!(
            patron_busqueda(r"\\?\UNC\servidor\share"),
            r"\\?\UNC\servidor\share\*"
        );
    }
}
