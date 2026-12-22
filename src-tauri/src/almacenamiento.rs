//! DSTForge v2.0.0 — Bloque 3C: análisis de almacenamiento de la pestaña
//! «Carpetas y archivos» (réplica 1:1 de `core/almacenamiento.py`):
//!
//!   * buscador de archivos pesados por categorías (`GET/POST
//!     /api/almacenamiento/pesados`), con búsqueda en segundo plano y estado
//!     sondeable por el frontend;
//!   * detector de duplicados seguro en 3 fases (tamaño exacto -> hash
//!     parcial de 64 KB -> SHA-256 completo) (`GET/POST
//!     /api/almacenamiento/duplicados`);
//!   * envío SELECCIONADO de copias a la Papelera con validación de grupo
//!     («nunca borrar todas las copias») (`POST
//!     /api/almacenamiento/duplicados/papelera`);
//!   * envío genérico de restos tras desinstalar apps (`POST
//!     /api/almacenamiento/papelera`).
//!
//! Reglas de seguridad heredadas de AAL: los análisis NO siguen enlaces
//! (junctions/symlinks), los análisis de duplicados bloquean rutas críticas
//! del sistema (Windows, Program Files, ProgramData, $Recycle.Bin, raíces de
//! unidad y rutas no locales), y TODO envío a la Papelera es recuperable
//! (SHFileOperationW + FOF_ALLOWUNDO, nunca borrado permanente).

use axum::response::Response;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use crate::api_common;

// ---------------------------------------------------------------------------
// Reloj monótono (equivalente a `time.monotonic()` de Python)
// ---------------------------------------------------------------------------

/// Punto de referencia para los segundos monótonos: todos los campos `*_s`
/// del estado se miden desde aquí.
static REF_MONO: OnceLock<Instant> = OnceLock::new();

fn mono_s() -> f64 {
    REF_MONO.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// Redondea a 1 decimal (`round(x, 1)` de Python).
fn redondear1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

// ---------------------------------------------------------------------------
// Helpers de rutas
// ---------------------------------------------------------------------------

/// `abspath(expanduser(ruta))`: expande `~` inicial al perfil de usuario y
/// absolutiza (sin resolver symlinks), como AAL.
fn ruta_abs_expandida(ruta: &str) -> String {
    let ruta = ruta.trim();
    let expandida = if ruta == "~" {
        std::env::var("USERPROFILE").unwrap_or_default()
    } else if ruta.starts_with("~/") || ruta.starts_with("~\\") {
        format!("{}{}", std::env::var("USERPROFILE").unwrap_or_default(), &ruta[1..])
    } else {
        ruta.to_string()
    };
    crate::api_limpieza::abspath(&expandida)
}

/// Carpeta «Descargas» del usuario como ruta inicial sugerida de la UI
/// (`os.path.join(os.path.expanduser("~"), "Downloads")`).
fn carpeta_sugerida() -> String {
    format!("{}\\Downloads", std::env::var("USERPROFILE").unwrap_or_default())
}

/// Carpetas críticas del sistema (normcase) bajo la unidad del sistema
/// (`_dirs_criticas`).
fn dirs_criticas() -> Vec<String> {
    let unidad = crate::api_common::unidad_sistema();
    [
        format!("{unidad}Windows"),
        format!("{unidad}Program Files"),
        format!("{unidad}Program Files (x86)"),
        format!("{unidad}ProgramData"),
        format!("{unidad}$Recycle.Bin"),
    ]
    .iter()
    .map(|d| crate::api_limpieza::normcase(d))
    .collect()
}

/// True si `ruta` es (o cuelga de) una ruta crítica que NO se escanea
/// (`_ruta_bloqueada`): bloquea rutas no locales (UNC/relativas), raíces de
/// unidad, Windows, Program Files[(x86)], ProgramData y $Recycle.Bin.
///
/// v2.1.1 (IMP-11): además de la comparación léxica, los componentes `.`/`..`
/// se resuelven ANTES de comparar (así `C:\Users\x\..\..\Windows` ya no evade
/// el bloqueo), y si la ruta existe se rechaza cuando es symlink/reparse point
/// o cuando `canonicalize()` aterriza en una crítica o en una UNC.
fn ruta_bloqueada(ruta: &str) -> bool {
    let abso = crate::api_common::normaliza_puntos(&ruta_abs_expandida(ruta));
    let bytes = abso.as_bytes();
    if bytes.len() < 3
        || !bytes[0].is_ascii_alphabetic()
        || bytes[1] != b':'
        || bytes[2] != b'\\'
    {
        return true; // no local (UNC, relativa...): rechazar
    }
    if abso.trim_end_matches('\\').len() <= 2 {
        return true; // raíz de unidad sola ("c:" o "c:\")
    }
    if bloquea_critica(&abso) {
        return true;
    }
    // Comprobación sobre el sistema de archivos (solo si la ruta existe).
    let camino = std::path::PathBuf::from(&abso);
    if !camino.exists() {
        return false;
    }
    if crate::api_common::es_reparse_point(&camino) {
        return true; // symlink o junction: se escanea el destino real
    }
    if let Ok(canonical) = std::fs::canonicalize(&camino) {
        // `canonicalize()` devuelve «\\?\C:\...»: sin desprefijar, el chequeo
        // de UNC confunde el prefijo verbatim con una UNC real.
        let verbatim = crate::api_common::normaliza_puntos(&canonical.to_string_lossy());
        let canon = crate::api_common::desprefijo_verbatim(&verbatim);
        if canon.starts_with('\\') {
            return true; // resuelve a una UNC
        }
        if bloquea_critica(&canon) {
            return true;
        }
    }
    false
}

/// True si `abso` (normcase, con `.`/`..` ya resueltos) es o cuelga de una
/// carpeta crítica del sistema.
fn bloquea_critica(abso: &str) -> bool {
    for d in dirs_criticas() {
        let d = d.trim_end_matches('\\').to_string();
        if abso == d || abso.starts_with(&format!("{d}\\")) {
            return true;
        }
    }
    false
}

/// Extensión en minúsculas (con punto), como `os.path.splitext(...)[1]`.
fn extension(nombre: &str) -> String {
    match nombre.rfind('.') {
        Some(i) if i > 0 => nombre[i..].to_lowercase(),
        _ => String::new(),
    }
}

/// Nombre base de una ruta, como `os.path.basename`.
fn basename(ruta: &str) -> String {
    let ruta = ruta.trim_end_matches('\\');
    match ruta.rfind('\\') {
        Some(i) => ruta[i + 1..].to_string(),
        None => ruta.to_string(),
    }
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

// ---------------------------------------------------------------------------
// Buscador de archivos pesados (`CATEGORIAS_PESADOS` + `buscar_pesados`)
// ---------------------------------------------------------------------------

/// Categorías de extensión para localizar archivos grandes olvidados.
fn categorias_pesados() -> Vec<(&'static str, &'static [&'static str])> {
    vec![
        ("iso", &[".iso"]),
        (
            "comprimidos",
            &[
                ".zip", ".rar", ".7z", ".tar", ".gz", ".bz2", ".xz", ".cab", ".zst",
            ],
        ),
        (
            "instaladores",
            &[".exe", ".msi", ".msix", ".appx", ".apk"],
        ),
        (
            "videos",
            &[
                ".mp4", ".mkv", ".avi", ".mov", ".wmv", ".flv", ".webm", ".m4v",
                ".mpg", ".mpeg", ".ts",
            ],
        ),
    ]
}

/// Conjunto de extensiones válidas de una categoría; None = todas.
fn extensiones_pesados(categoria: &str) -> Option<HashSet<String>> {
    if categoria.is_empty() || categoria == "todo" || categoria == "todos" {
        return None;
    }
    let exts = categorias_pesados()
        .into_iter()
        .find(|(nombre, _)| *nombre == categoria)
        .map(|(_, exts)| exts.to_vec())
        .unwrap_or_default();
    Some(exts.into_iter().map(|e| e.to_string()).collect())
}

const MAX_PESADOS: usize = 500; // resultados devueltos como máximo
const MIN_BYTES_PESADOS: u64 = 1024 * 1024; // 1 MB (mínimo del filtro)
const MAX_BYTES_PESADOS: u64 = 100 * 1024 * 1024 * 1024; // 100 GB (máximo sensato)

/// Estado en vivo de la búsqueda de pesados (equivalente a `_PESADOS_ESTADO`
/// de core/almacenamiento.py, protegido por su propio Mutex).
#[derive(Default, Clone)]
struct EstadoPesados {
    running: bool,
    inicio: f64,
    raiz: String,
    min_bytes: u64,
    categoria: String,
    archivos: u64,
    bytes: u64,
    actual: String,
    resultado: Option<Value>,
    error: Option<String>,
    segundos: f64,
}

static PESADOS_ESTADO: OnceLock<Mutex<EstadoPesados>> = OnceLock::new();

fn estado_pesados() -> &'static Mutex<EstadoPesados> {
    PESADOS_ESTADO.get_or_init(|| Mutex::new(EstadoPesados::default()))
}

/// Serializa el estado con las mismas claves JSON que el dict de Python.
fn estado_pesados_json(e: &EstadoPesados) -> Value {
    let mut m = Map::new();
    m.insert("running".into(), json!(e.running));
    m.insert("inicio".into(), json!(e.inicio));
    m.insert("raiz".into(), json!(e.raiz));
    m.insert("min_bytes".into(), json!(e.min_bytes));
    m.insert("categoria".into(), json!(e.categoria));
    m.insert("archivos".into(), json!(e.archivos));
    m.insert("bytes".into(), json!(e.bytes));
    m.insert("actual".into(), json!(e.actual));
    m.insert(
        "resultado".into(),
        e.resultado.clone().unwrap_or(Value::Null),
    );
    m.insert(
        "error".into(),
        match &e.error {
            Some(s) => json!(s),
            None => Value::Null,
        },
    );
    m.insert("segundos".into(), json!(e.segundos));
    Value::Object(m)
}

/// Copia del estado de la búsqueda (con `transcurrida_s` si está corriendo),
/// equivalente a `_estado_pesados`.
fn estado_pesados_copia() -> Value {
    let e = estado_pesados()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let mut v = estado_pesados_json(&e);
    if e.running && e.inicio > 0.0 {
        v["transcurrida_s"] = json!(redondear1(mono_s() - e.inicio));
    }
    v
}

/// Archivos >= min_bytes de la categoría, recursivo y SIN seguir enlaces.
/// Actualiza los contadores en vivo del estado (archivos/bytes/actual) y
/// devuelve `[{bytes, ruta, ext}]` ordenado por tamaño descendente
/// (desempate: ruta en minúsculas), como `buscar_pesados` de AAL.
fn buscar_pesados(raiz: &str, min_bytes: u64, categoria: &str) -> Vec<Value> {
    let exts = extensiones_pesados(categoria);
    let mut encontrados = Vec::new();
    let mut pila = vec![crate::api_limpieza::abspath(raiz)];
    while let Some(carpeta) = pila.pop() {
        {
            let mut e = estado_pesados()
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            e.actual = carpeta.clone();
        }
        let Ok(lectura) = std::fs::read_dir(&carpeta) else {
            continue; // sin permiso: se omite la carpeta
        };
        for entry in lectura.flatten() {
            let path = entry.path();
            let path_s = path.to_string_lossy().to_string();
            if crate::api_limpieza::es_enlace(&path_s) {
                continue; // junction/symlink: nunca se sigue
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                pila.push(path_s);
                continue;
            }
            let tam = meta.len();
            if tam < min_bytes {
                continue;
            }
            let nombre = entry.file_name().to_string_lossy().to_string();
            let ext = extension(&nombre);
            if let Some(set) = &exts {
                if !set.contains(&ext) {
                    continue;
                }
            }
            encontrados.push(json!({ "bytes": tam, "ruta": path_s, "ext": ext }));
            {
                let mut e = estado_pesados()
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                e.archivos += 1;
                e.bytes += tam;
            }
        }
    }
    // Orden: tamaño descendente, desempate por ruta en minúsculas.
    encontrados.sort_by(|a, b| {
        let ba = a["bytes"].as_u64().unwrap_or(0);
        let bb = b["bytes"].as_u64().unwrap_or(0);
        bb.cmp(&ba).then_with(|| {
            let ra = a["ruta"].as_str().unwrap_or("").to_lowercase();
            let rb = b["ruta"].as_str().unwrap_or("").to_lowercase();
            ra.cmp(&rb)
        })
    });
    encontrados.truncate(MAX_PESADOS);
    encontrados
}

/// Valida y lanza la búsqueda de archivos pesados en segundo plano
/// (`iniciar_busqueda_pesados`). Devuelve la ruta normalizada o el mensaje
/// de error (el handler responde 400).
fn iniciar_busqueda_pesados(ruta: &str, min_bytes: u64, categoria: &str) -> Result<String, String> {
    let crudo = ruta.trim();
    if crudo.is_empty() {
        return Err("Falta la ruta de la carpeta a buscar".to_string());
    }
    let raiz = ruta_abs_expandida(crudo);
    if !Path::new(&raiz).is_dir() {
        return Err(format!("No existe la ruta: {raiz}"));
    }
    let min_bytes = min_bytes.clamp(MIN_BYTES_PESADOS, MAX_BYTES_PESADOS);
    let categoria = categoria.trim().to_lowercase();
    let categoria = if categoria.is_empty() {
        "todo".to_string()
    } else {
        categoria
    };
    if categoria != "todo"
        && categoria != "todos"
        && !categorias_pesados().iter().any(|(n, _)| *n == categoria)
    {
        return Err(format!("Categoría no válida: {categoria}"));
    }
    {
        let mut e = estado_pesados()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if e.running {
            return Err("Ya hay una búsqueda de pesados en curso".to_string());
        }
        *e = EstadoPesados {
            running: true,
            inicio: mono_s(),
            raiz: raiz.clone(),
            min_bytes,
            categoria: categoria.clone(),
            ..Default::default()
        };
    }
    // Hilo en segundo plano: el frontend sondea el GET.
    // (v2.2 I10: se quitó el `catch_unwind` — con `panic = "abort"` en release
    // nunca hay unwinding que capturar, así que era código muerto engañoso.)
    let raiz_hilo = raiz.clone();
    std::thread::spawn(move || {
        let t0 = mono_s();
        let res = buscar_pesados(&raiz_hilo, min_bytes, &categoria);
        let mut e = estado_pesados()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        e.running = false;
        e.resultado = Some(Value::Array(res));
        e.segundos = redondear1(mono_s() - t0);
    });
    Ok(raiz)
}

// ---------------------------------------------------------------------------
// Detector de duplicados seguro por carpeta (3 fases)
// ---------------------------------------------------------------------------

const HASH_PARCIAL_BYTES: u64 = 64 * 1024; // cribado rápido: primeros 64 KB
const MAX_DUP_ARCHIVOS: usize = 200_000; // límite de archivos analizados
const MAX_DUP_GRUPOS: usize = 200; // grupos devueltos como máximo

// Atributos de archivo deshidratado en la nube (OneDrive/Drive): no se abren.
const ATTR_OFFLINE: u32 = 0x1000;
const ATTR_RECALL_ON_DATA_ACCESS: u32 = 0x00400000;

/// Estado del análisis de duplicados (equivalente a `_DUP_ESTADO`).
#[derive(Default, Clone)]
struct EstadoDuplicados {
    running: bool,
    inicio: f64,
    ruta: String,
    scan_id: Option<String>,
    archivos: u64,
    bytes: u64,
    actual: String,
    grupos: Option<Value>,
    ahorro_bytes: u64,
    error: Option<String>,
    segundos: f64,
}

static DUP_ESTADO: OnceLock<Mutex<EstadoDuplicados>> = OnceLock::new();

fn estado_duplicados() -> &'static Mutex<EstadoDuplicados> {
    DUP_ESTADO.get_or_init(|| Mutex::new(EstadoDuplicados::default()))
}

fn estado_duplicados_json(e: &EstadoDuplicados) -> Value {
    let mut m = Map::new();
    m.insert("running".into(), json!(e.running));
    m.insert("inicio".into(), json!(e.inicio));
    m.insert("ruta".into(), json!(e.ruta));
    m.insert(
        "scan_id".into(),
        match &e.scan_id {
            Some(s) => json!(s),
            None => Value::Null,
        },
    );
    m.insert("archivos".into(), json!(e.archivos));
    m.insert("bytes".into(), json!(e.bytes));
    m.insert("actual".into(), json!(e.actual));
    m.insert(
        "grupos".into(),
        e.grupos.clone().unwrap_or(Value::Null),
    );
    m.insert("ahorro_bytes".into(), json!(e.ahorro_bytes));
    m.insert(
        "error".into(),
        match &e.error {
            Some(s) => json!(s),
            None => Value::Null,
        },
    );
    m.insert("segundos".into(), json!(e.segundos));
    Value::Object(m)
}

/// Copia del estado del análisis de duplicados (con `transcurrida_s`),
/// equivalente a `_estado_duplicados`.
fn estado_duplicados_copia() -> Value {
    let e = estado_duplicados()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let mut v = estado_duplicados_json(&e);
    if e.running && e.inicio > 0.0 {
        v["transcurrida_s"] = json!(redondear1(mono_s() - e.inicio));
    }
    v
}

/// SHA-256 del archivo completo o de los primeros `nbytes` (hex); None si no
/// se puede leer (`_hash_archivo`). Lee en pasos de 1 MB.
fn hash_archivo(ruta: &str, nbytes: Option<u64>) -> Option<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;

    let mut archivo = std::fs::File::open(ruta).ok()?;
    let mut hasher = Sha256::new();
    let mut restante = nbytes;
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        let paso = match restante {
            None => buf.len(),
            Some(r) => std::cmp::min(buf.len(), r as usize),
        };
        let mut leidos = 0usize;
        while leidos < paso {
            match archivo.read(&mut buf[leidos..paso]) {
                Ok(0) => break,
                Ok(n) => leidos += n,
                Err(_) => return None,
            }
        }
        if leidos == 0 {
            break;
        }
        hasher.update(&buf[..leidos]);
        if let Some(r) = restante.as_mut() {
            *r = r.saturating_sub(leidos as u64);
            if *r == 0 {
                break;
            }
        }
    }
    Some(format!("{:x}", hasher.finalize()))
}

/// Hash rápido de los primeros 64 KB; None si el archivo no se puede leer
/// (`_hash_parcial`).
fn hash_parcial(ruta: &str) -> Option<String> {
    hash_archivo(ruta, Some(HASH_PARCIAL_BYTES))
}

/// Hash SHA-256 completo; None si el archivo no se puede leer
/// (`_hash_completo`).
fn hash_completo(ruta: &str) -> Option<String> {
    hash_archivo(ruta, None)
}

/// Detección completa en 3 fases (devuelve grupos, archivos, bytes),
/// equivalente a `_detectar_duplicados`:
///
///   1. tamaño exacto (> 0 bytes), agrupando solo tamaños compartidos;
///   2. hash parcial de los primeros 64 KB para descartar rápido;
///   3. SHA-256 completo solo en los candidatos que superan las dos fases.
///
/// Cada grupo: `{bytes, archivos, ahorro_bytes, fecha, lista:[{ruta, nombre,
/// fecha_mod}]}` ordenado por espacio recuperable descendente.
fn detectar_duplicados(raiz: &str) -> (Vec<Value>, u64, u64) {
    use std::os::windows::fs::MetadataExt;

    // ---- Fase 1: enumerar y agrupar por tamaño exacto --------------------
    let mut candidatos: Vec<(String, u64)> = Vec::new();
    let mut pila = vec![raiz.to_string()];
    'externo: while let Some(carpeta) = pila.pop() {
        {
            let mut e = estado_duplicados()
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            e.actual = carpeta.clone();
        }
        let Ok(lectura) = std::fs::read_dir(&carpeta) else {
            continue;
        };
        for entry in lectura.flatten() {
            let path = entry.path();
            let path_s = path.to_string_lossy().to_string();
            if crate::api_limpieza::es_enlace(&path_s) {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                pila.push(path_s);
                continue;
            }
            if meta.file_attributes() & (ATTR_OFFLINE | ATTR_RECALL_ON_DATA_ACCESS) != 0 {
                continue; // nube deshidratada: no se abre el archivo
            }
            let tam = meta.len();
            if tam == 0 {
                continue;
            }
            candidatos.push((path_s, tam));
            if candidatos.len() >= MAX_DUP_ARCHIVOS {
                break 'externo;
            }
        }
    }
    let mut por_tam: HashMap<u64, Vec<String>> = HashMap::new();
    for (ruta, tam) in &candidatos {
        por_tam.entry(*tam).or_default().push(ruta.clone());
    }
    let por_tam: Vec<(u64, Vec<String>)> = por_tam
        .into_iter()
        .filter(|(_, rs)| rs.len() >= 2)
        .collect();
    // Tamaños más grandes primero.
    let mut tamanos: Vec<u64> = por_tam.iter().map(|(t, _)| *t).collect();
    tamanos.sort_unstable_by(|a, b| b.cmp(a));

    // ---- Fases 2 y 3: hash parcial -> SHA-256 completo -------------------
    let mut grupos: Vec<Value> = Vec::new();
    for tam in tamanos {
        let Some(rutas) = por_tam.iter().find(|(t, _)| *t == tam).map(|(_, r)| r.clone()) else {
            continue;
        };
        let mut por_prefijo: HashMap<String, Vec<String>> = HashMap::new();
        for r in &rutas {
            if let Some(hp) = hash_parcial(r) {
                por_prefijo.entry(hp).or_default().push(r.clone());
            }
        }
        for sub in por_prefijo.values() {
            if sub.len() < 2 {
                continue;
            }
            let mut por_full: HashMap<String, Vec<String>> = HashMap::new();
            for r in sub {
                if let Some(hf) = hash_completo(r) {
                    por_full.entry(hf).or_default().push(r.clone());
                }
            }
            for finales in por_full.values() {
                if finales.len() < 2 {
                    continue;
                }
                let mut lista: Vec<Value> = Vec::new();
                let mut fecha_max = 0.0f64;
                for r in finales {
                    let mtime = mtime_epoch(r);
                    if mtime > fecha_max {
                        fecha_max = mtime;
                    }
                    lista.push(json!({
                        "ruta": r,
                        "nombre": basename(r),
                        "fecha_mod": mtime,
                    }));
                }
                if lista.len() < 2 {
                    continue;
                }
                // Orden interno: ruta en minúsculas.
                lista.sort_by(|a, b| {
                    let ra = a["ruta"].as_str().unwrap_or("").to_lowercase();
                    let rb = b["ruta"].as_str().unwrap_or("").to_lowercase();
                    ra.cmp(&rb)
                });
                grupos.push(json!({
                    "bytes": tam,
                    "archivos": lista.len(),
                    "ahorro_bytes": tam.saturating_mul((lista.len() - 1) as u64),
                    "fecha": fecha_max,
                    "lista": lista,
                }));
                if grupos.len() >= MAX_DUP_GRUPOS {
                    break;
                }
            }
        }
        if grupos.len() >= MAX_DUP_GRUPOS {
            break;
        }
    }
    // Orden final: ahorro descendente, desempate por bytes.
    // Orden final: ahorro descendente, desempate por bytes ascendente.
    grupos.sort_by(|a, b| {
        let ahorro_a = a["ahorro_bytes"].as_u64().unwrap_or(0);
        let ahorro_b = b["ahorro_bytes"].as_u64().unwrap_or(0);
        let bytes_a = a["bytes"].as_u64().unwrap_or(0);
        let bytes_b = b["bytes"].as_u64().unwrap_or(0);
        ahorro_b
            .cmp(&ahorro_a)
            .then_with(|| bytes_a.cmp(&bytes_b))
    });
    grupos.truncate(MAX_DUP_GRUPOS);
    let n_bytes: u64 = candidatos.iter().map(|(_, t)| *t).sum();
    (grupos, candidatos.len() as u64, n_bytes)
}

/// Valida la ruta y lanza la detección de duplicados en segundo plano
/// (`iniciar_busqueda_duplicados`). Bloquea rutas críticas del sistema.
/// Devuelve (raiz, scan_id) o el mensaje de error (el handler responde 400).
fn iniciar_busqueda_duplicados(ruta: &str) -> Result<(String, String), String> {
    let crudo = ruta.trim();
    if crudo.is_empty() {
        return Err("Falta la ruta de la carpeta".to_string());
    }
    let raiz = ruta_abs_expandida(crudo);
    if ruta_bloqueada(&raiz) {
        return Err(
            "Ruta bloqueada: se prohíbe escanear rutas críticas del sistema \
             (Windows, Program Files, ProgramData...)"
                .to_string(),
        );
    }
    if !Path::new(&raiz).is_dir() {
        return Err(format!("No existe la ruta: {raiz}"));
    }
    let scan_id = uuid::Uuid::new_v4().to_string();
    {
        let mut e = estado_duplicados()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if e.running {
            return Err("Ya hay un análisis de duplicados en curso".to_string());
        }
        *e = EstadoDuplicados {
            running: true,
            inicio: mono_s(),
            ruta: raiz.clone(),
            scan_id: Some(scan_id.clone()),
            ..Default::default()
        };
    }
    // (v2.2 I10: sin `catch_unwind`; con `panic = "abort"` en release nunca
    // hay unwinding que capturar.)
    let raiz_hilo = raiz.clone();
    std::thread::spawn(move || {
        let t0 = mono_s();
        let (grupos, n_archivos, n_bytes) = detectar_duplicados(&raiz_hilo);
        let ahorro: u64 = grupos
            .iter()
            .map(|g| g["ahorro_bytes"].as_u64().unwrap_or(0))
            .sum();
        let mut e = estado_duplicados()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        e.running = false;
        e.grupos = Some(Value::Array(grupos));
        e.archivos = n_archivos;
        e.bytes = n_bytes;
        e.ahorro_bytes = ahorro;
        e.segundos = redondear1(mono_s() - t0);
    });
    Ok((raiz, scan_id))
}

/// Valida la selección de duplicados contra el análisis vigente
/// (`_validar_seleccion_duplicados`). Reglas:
///
///   * el scan_id debe coincidir con el del último análisis;
///   * cada ruta debe pertenecer a un grupo detectado;
///   * en NINGÚN grupo se pueden seleccionar todas sus copias: siempre debe
///     conservarse al menos una.
///
/// Devuelve (validas, invalidas, error); `Some(error)` => 400.
fn validar_seleccion_duplicados(
    scan_id: &str,
    rutas: &Value,
) -> (Vec<String>, Vec<Value>, Option<String>) {
    let estado = estado_duplicados()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let Some(activo) = estado.scan_id.clone() else {
        return (
            vec![],
            vec![],
            Some(
                "scan_id de duplicados obsoleto o desconocido; vuelve a buscar"
                    .to_string(),
            ),
        );
    };
    if scan_id != activo {
        return (
            vec![],
            vec![],
            Some(
                "scan_id de duplicados obsoleto o desconocido; vuelve a buscar"
                    .to_string(),
            ),
        );
    }
    if estado.running {
        return (vec![], vec![], Some("hay un análisis de duplicados en curso".to_string()));
    }
    let grupos: Vec<Value> = estado
        .grupos
        .as_ref()
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    // Pertenencia: normcase(abspath(ruta)) -> índice de grupo.
    let mut pertenencia: HashMap<String, usize> = HashMap::new();
    for (gi, g) in grupos.iter().enumerate() {
        if let Some(lista) = g.get("lista").and_then(Value::as_array) {
            for f in lista {
                if let Some(r) = f.get("ruta").and_then(Value::as_str) {
                    pertenencia.insert(crate::api_limpieza::normcase(&ruta_abs_expandida(r)), gi);
                }
            }
        }
    }
    let Some(sel_rutas) = rutas.as_array() else {
        return (
            vec![],
            vec![],
            Some("Falta la lista de archivos seleccionados".to_string()),
        );
    };
    if sel_rutas.is_empty() {
        return (
            vec![],
            vec![],
            Some("Falta la lista de archivos seleccionados".to_string()),
        );
    }
    let mut invalidas: Vec<Value> = Vec::new();
    let mut sel_por_grupo: HashMap<usize, Vec<String>> = HashMap::new();
    for r in sel_rutas {
        let rs = r.as_str().unwrap_or("").trim().to_string();
        let clave = crate::api_limpieza::normcase(&ruta_abs_expandida(&rs));
        match pertenencia.get(&clave) {
            None => invalidas.push(json!({
                "ruta": rs,
                "motivo": "fuera del análisis de duplicados",
            })),
            Some(gi) => sel_por_grupo.entry(*gi).or_default().push(rs),
        }
    }
    // Regla de oro: nunca eliminar todas las copias de un mismo grupo.
    let mut violaciones: Vec<String> = Vec::new();
    for (gi, sel) in &sel_por_grupo {
        let lista = grupos
            .get(*gi)
            .and_then(|g| g.get("lista"))
            .and_then(Value::as_array);
        let total = lista.map(|l| l.len()).unwrap_or(0);
        if sel.len() >= total {
            let muestra = lista
                .and_then(|l| l.first())
                .and_then(|f| f.get("nombre"))
                .and_then(Value::as_str)
                .unwrap_or("?");
            violaciones.push(muestra.to_string());
        }
    }
    if !violaciones.is_empty() {
        return (
            vec![],
            vec![],
            Some(format!(
                "Debes conservar al menos una copia de cada grupo (afecta a: {})",
                violaciones.join(", ")
            )),
        );
    }
    let mut validas: Vec<String> = Vec::new();
    for sel in sel_por_grupo.values() {
        for rs in sel {
            let abso = ruta_abs_expandida(rs);
            if !crate::api_common::ruta_papelera_permitida(&abso) {
                invalidas.push(json!({
                    "ruta": rs,
                    "motivo": "ruta crítica del sistema",
                }));
            } else if !Path::new(&abso).exists() {
                invalidas.push(json!({ "ruta": rs, "motivo": "no existe" }));
            } else {
                validas.push(abso);
            }
        }
    }
    if validas.is_empty() {
        return (vec![], vec![], Some("ninguna ruta seleccionada es válida".to_string()));
    }
    (validas, invalidas, None)
}

/// Resultado común de los envíos a la papelera (misma shape que
/// `enviar_duplicados_a_papelera` / `enviar_restos_a_papelera` de AAL).
fn resultado_papelera(
    ok: bool,
    movidas: usize,
    invalidas: Vec<Value>,
    liberado: u64,
) -> Value {
    json!({
        "ok": ok,
        "movidas": movidas,
        "invalidas": invalidas,
        "liberado_bytes": if ok { liberado } else { 0 },
        "error": if ok {
            Value::Null
        } else {
            json!("SHFileOperationW falló o la operación se abortó")
        },
        "validacion": false,
        "simulado": false,
    })
}

/// Valida (regla de grupo + rutas seguras) y envía copias a la Papelera
/// (`enviar_duplicados_a_papelera`). Audita en dstforge_log.txt. Nunca borra
/// de forma permanente: FOF_ALLOWUNDO garantiza que todo quede recuperable.
fn enviar_duplicados_a_papelera(scan_id: &str, rutas: &Value) -> Value {
    let (validas, invalidas, error) = validar_seleccion_duplicados(scan_id, rutas);
    let marca = crate::api_common::marca_local();
    if let Some(error) = error {
        return json!({
            "ok": false,
            "movidas": 0,
            "invalidas": invalidas,
            "liberado_bytes": 0,
            "error": error,
            "validacion": true,
            "simulado": false,
        });
    }
    let mut liberado = 0u64;
    for r in &validas {
        liberado += crate::api_limpieza::tamano_archivo(r);
    }
    let (ok, movidas) = crate::api_common::enviar_a_papelera(&validas);
    crate::api_limpieza::auditar_papelera(
        &marca,
        "Duplicados",
        &validas,
        movidas,
        &invalidas,
        ok,
    );
    resultado_papelera(ok, movidas, invalidas, liberado)
}

/// Valida y envía carpetas de restos a la Papelera
/// (`enviar_restos_a_papelera`, sin regla de grupo). Err(motivo) => 400.
fn enviar_restos_a_papelera(rutas: &Value) -> Result<Value, String> {
    let (validas, invalidas) = crate::api_limpieza::validar_rutas_papelera(rutas)?;
    let marca = crate::api_common::marca_local();
    let mut liberado = 0u64;
    for r in &validas {
        if Path::new(r).is_dir() {
            liberado += crate::api_limpieza::medir_carpeta_segura(r).0;
        } else {
            liberado += crate::api_limpieza::tamano_archivo(r);
        }
    }
    let (ok, movidas) = crate::api_common::enviar_a_papelera(&validas);
    crate::api_limpieza::auditar_papelera(
        &marca,
        "Restos de apps",
        &validas,
        movidas,
        &invalidas,
        ok,
    );
    Ok(resultado_papelera(ok, movidas, invalidas, liberado))
}

// ---------------------------------------------------------------------------
// Handlers HTTP
// ---------------------------------------------------------------------------

/// `GET /api/almacenamiento/pesados`: estado del buscador (solo lectura).
/// «sugerida» ofrece al frontend una carpeta inicial sensata.
pub async fn api_pesados() -> Response {
    let mut estado = estado_pesados_copia();
    estado["ok"] = json!(true);
    estado["sugerida"] = json!(carpeta_sugerida());
    crate::api_common::json_resp(estado)
}

/// `POST /api/almacenamiento/pesados`: lanza la búsqueda en segundo plano;
/// el frontend sondea `GET /api/almacenamiento/pesados`. Errores de
/// validación -> 400 `{"error": ...}`; éxito -> `{"ok": true, "ruta": ...}`.
pub async fn api_pesados_iniciar(
    axum::extract::State(estado): axum::extract::State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: axum::http::HeaderMap,
    body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let cuerpo = crate::api_common::cuerpo_json(&body);
    // Python: `int(float(cuerpo.get("min_bytes") or 0))`; <= 0 -> 400.
    let min_bytes = cuerpo
        .get("min_bytes")
        .and_then(|v| v.as_f64())
        .filter(|n| n.is_finite() && *n > 0.0)
        .map(|n| n as u64)
        .unwrap_or(0);
    if min_bytes == 0 {
        return crate::api_common::json_error(
            400,
            "Falta o no es válido el tamaño mínimo (min_bytes)",
        );
    }
    let ruta = cuerpo
        .get("ruta")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let categoria = cuerpo
        .get("categoria")
        .and_then(Value::as_str)
        .unwrap_or("todo")
        .to_string();
    match api_common::bloqueante(move || {
        iniciar_busqueda_pesados(&ruta, min_bytes, &categoria)
    })
    .await
    {
        Ok(Ok(raiz)) => crate::api_common::json_resp(json!({ "ok": true, "ruta": raiz })),
        Ok(Err(mensaje)) => crate::api_common::json_error(400, &mensaje),
        Err(e) => crate::api_common::json_error(500, &e),
    }
}

/// `GET /api/almacenamiento/duplicados`: estado del análisis (solo lectura).
pub async fn api_duplicados() -> Response {
    let mut estado = estado_duplicados_copia();
    estado["ok"] = json!(true);
    estado["sugerida"] = json!(carpeta_sugerida());
    crate::api_common::json_resp(estado)
}

/// `POST /api/almacenamiento/duplicados`: lanza el análisis en 3 fases; el
/// frontend sondea `GET /api/almacenamiento/duplicados`. Éxito ->
/// `{"ok": true, "ruta": ..., "scan_id": ...}`; errores -> 400.
pub async fn api_duplicados_iniciar(
    axum::extract::State(estado): axum::extract::State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: axum::http::HeaderMap,
    body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let cuerpo = crate::api_common::cuerpo_json(&body);
    let ruta = cuerpo
        .get("ruta")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match api_common::bloqueante(move || iniciar_busqueda_duplicados(&ruta)).await {
        Ok(Ok((raiz, scan_id))) => crate::api_common::json_resp(
            json!({ "ok": true, "ruta": raiz, "scan_id": scan_id }),
        ),
        Ok(Err(mensaje)) => crate::api_common::json_error(400, &mensaje),
        Err(e) => crate::api_common::json_error(500, &e),
    }
}

/// `POST /api/almacenamiento/duplicados/papelera`: envía copias
/// SELECCIONADAS a la Papelera (SHFileOperationW con FOF_ALLOWUNDO). El
/// backend rechaza la selección si intenta eliminar todas las copias de un
/// grupo (400 con `validacion: true`); fallo del envío -> 500.
pub async fn api_duplicados_papelera(
    axum::extract::State(estado): axum::extract::State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: axum::http::HeaderMap,
    body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let cuerpo = crate::api_common::cuerpo_json(&body);
    let scan_id = cuerpo
        .get("scan_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let rutas = cuerpo.get("rutas").cloned().unwrap_or(Value::Null);
    let resultado = api_common::bloqueante(move || {
        enviar_duplicados_a_papelera(&scan_id, &rutas)
    })
    .await
    .unwrap_or_else(|e| {
        json!({
            "ok": false,
            "movidas": 0,
            "invalidas": [],
            "liberado_bytes": 0,
            "error": e,
            "validacion": false,
            "simulado": false,
        })
    });
    let ok = resultado.get("ok").and_then(Value::as_bool).unwrap_or(false);
    let validacion = resultado
        .get("validacion")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if ok {
        crate::api_common::json_resp(resultado)
    } else if validacion {
        crate::api_common::json_resp_codigo(400, resultado)
    } else {
        crate::api_common::json_resp_codigo(500, resultado)
    }
}

/// `POST /api/almacenamiento/papelera`: envío genérico a la Papelera
/// (restos tras desinstalar apps); valida rutas críticas antes de mover
/// nada. ValueError -> 400 `{"error": ...}`; fallo del envío -> 500 con la
/// estructura completa.
pub async fn api_papelera_restos(
    axum::extract::State(estado): axum::extract::State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: axum::http::HeaderMap,
    body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let cuerpo = crate::api_common::cuerpo_json(&body);
    let rutas = cuerpo.get("rutas").cloned().unwrap_or(Value::Null);
    match api_common::bloqueante(move || enviar_restos_a_papelera(&rutas)).await {
        Ok(Ok(resultado)) => {
            let ok = resultado
                .get("ok")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if ok {
                crate::api_common::json_resp(resultado)
            } else {
                crate::api_common::json_resp_codigo(500, resultado)
            }
        }
        Ok(Err(mensaje)) => crate::api_common::json_error(400, &mensaje),
        Err(e) => crate::api_common::json_error(500, &e),
    }
}

// ---------------------------------------------------------------------------
// Pruebas unitarias (lógica pura, sin tocar el sistema ni la red)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn ruta_bloqueada_cubre_criticas_y_raices() {
        let unidad = crate::api_common::unidad_sistema(); // "C:\"
        assert!(ruta_bloqueada(&format!("{unidad}Windows")));
        assert!(ruta_bloqueada(&format!("{unidad}Windows\\System32")));
        assert!(ruta_bloqueada(&format!("{unidad}Program Files (x86)")));
        assert!(ruta_bloqueada(&format!("{unidad}ProgramData")));
        assert!(ruta_bloqueada(&format!("{unidad}$Recycle.Bin")));
        // Raíz de unidad sola y rutas no locales: bloqueadas.
        assert!(ruta_bloqueada("C:\\"));
        assert!(ruta_bloqueada("\\\\servidor\\recurso"));
        // Ruta vacía: `abspath("")` cae en el cwd (local y no crítico),
        // igual que Python; el handler rechaza el vacío ANTES de llegar aquí.
        assert!(!ruta_bloqueada(""));
        // Carpetas normales del usuario: permitidas para escanear.
        assert!(!ruta_bloqueada(&{
            let perfil = std::env::var("USERPROFILE").unwrap_or_default();
            format!("{perfil}\\Downloads")
        }));
    }

    #[test]
    fn categorias_pesados_conocidas() {
        let nombres: Vec<&str> =
            categorias_pesados().into_iter().map(|(n, _)| n).collect();
        assert_eq!(nombres, vec!["iso", "comprimidos", "instaladores", "videos"]);
        // "todo"/vacío = sin filtro; categoría desconocida = conjunto vacío.
        assert!(extensiones_pesados("todo").is_none());
        assert!(extensiones_pesados("").is_none());
        let exts = extensiones_pesados("comprimidos").unwrap();
        assert!(exts.contains(".zip"));
        assert!(exts.contains(".7z"));
        assert!(!exts.contains(".exe"));
        assert!(extensiones_pesados("no_existe").unwrap().is_empty());
    }

    #[test]
    fn hash_parcial_solo_lea_los_primeros_bytes() {
        let dir = std::env::temp_dir().join(format!(
            "dstforge_test_hash_{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let ruta = dir.join("amo.bin");
        let ruta_s = ruta.to_string_lossy().to_string();
        let faltante = dir.join("no_existe.bin");
        let faltante_s = faltante.to_string_lossy().to_string();
        // 1 KB de ceros + marca final: el hash parcial (64 KB cubre todo el
        // archivo) difiere del completo solo si el archivo supera 64 KB.
        let mut datos = vec![0u8; 1024];
        datos.extend_from_slice(b"DSTFORGE");
        std::fs::write(&ruta, &datos).unwrap();
        let hp = hash_parcial(&ruta_s).unwrap();
        let hc = hash_completo(&ruta_s).unwrap();
        assert_eq!(hp, hc); // archivo < 64 KB: parcial == completo
        assert_eq!(hp.len(), 64); // SHA-256 en hex
        // Archivo inexistente: None, sin pánico.
        assert!(hash_parcial(&faltante_s).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn seleccion_duplicados_rechaza_scan_id_desconocido() {
        // Sin análisis previo: cualquier selección se rechaza con 400.
        let (validas, invalidas, error) =
            validar_seleccion_duplicados("scan-inexistente", &json!(["a", "b"]));
        assert!(validas.is_empty());
        assert!(invalidas.is_empty());
        assert_eq!(
            error.as_deref(),
            Some("scan_id de duplicados obsoleto o desconocido; vuelve a buscar")
        );
    }

    #[test]
    fn extension_y_basename_equivalentes_a_python() {
        assert_eq!(extension("Video.MP4"), ".mp4");
        assert_eq!(extension("sin_extension"), "");
        assert_eq!(extension(".bashrc"), ""); // punto inicial: sin extensión
        assert_eq!(basename("C:\\Users\\ana\\Documento.iso"), "Documento.iso");
        assert_eq!(basename("C:\\"), "C:");
        assert_eq!(basename("relativa.txt"), "relativa.txt");
    }
    /// v2.1.1 IMP-11: un traversal con `..` no debe evadir el bloqueo de las
    /// carpetas críticas, y los componentes `.` intercalados se resuelven.
    #[test]
    fn ruta_bloqueada_resuelve_puntos_y_traversal() {
        let unidad = crate::api_common::unidad_sistema(); // "C:\"
        assert!(
            ruta_bloqueada(&format!("{unidad}Users\\test\\..\\..\\Windows\\System32")),
            "«{unidad}Users\\test\\..\\..\\Windows\\System32» debe quedar bloqueada"
        );
        // Traversal hacia ProgramData.
        assert!(
            ruta_bloqueada(&format!("{unidad}Windows\\..\\ProgramData\\Microsoft")),
            "el traversal a ProgramData debe quedar bloqueado"
        );
        // Componentes "." intercalados en una ruta crítica.
        assert!(
            ruta_bloqueada(&format!("{unidad}Windows\\System32\\.")),
            "«{unidad}Windows\\System32\\.» debe quedar bloqueada"
        );
        // Ruta normal del usuario: no bloqueada (con "." intercalado).
        let perfil = std::env::var("USERPROFILE").unwrap_or_default();
        assert!(!ruta_bloqueada(&format!("{perfil}\\.\\Downloads")), "descargas permitidas");
    }
}
