//! DSTForge v2.0.0 — monitor de procesos (puerto fiel de `core/procesos.py`
//! de DSTForge v1.7.0, Win32 puro vía FFI sin PowerShell ni tasklist).
//!
//! Funcionalidades:
//!
//! * `obtener_procesos(limite, agrupar)`: recolección nativa Win32
//!   (CreateToolhelp32Snapshot + Process32FirstW/Process32NextW +
//!   OpenProcess + K32GetProcessMemoryInfo + GetProcessTimes/GetSystemTimes),
//!   cálculo de `cpu_pct` con delta entre peticiones (snapshot global con
//!   mutex, primera muestra 0.0), agrupación por nombre y asistente RAM
//!   («Preparar RAM para IA / Juego») que lee TODOS los procesos antes de
//!   recortar por límite.
//! * `terminar_proceso(pid, nombre)`: terminación nativa Win32
//!   (`OpenProcess(PROCESS_TERMINATE)` + `TerminateProcess` + Toolhelp32) con
//!   validaciones estrictas (`PROCESOS_PROTEGIDOS`, pid <= 4, pid == pid propio,
//!   caracteres prohibidos) y auditoría en `dstforge_log.txt`.
//! * `listar_servicios_clave()`: servicios clave de Windows vía SCM nativo
//!   (`win_scm.rs`).
//!
//! El contrato JSON es idéntico byte a byte a lo que consume `static/app.js`
//! de AAL (DSTForge v1.7.0).

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};

use crate::api_common;
use crate::config;

// ---------------------------------------------------------------------------
// Estructuras Win32 ( Toolhelp32 / psapi ) — replican los ctypes de Python
// ---------------------------------------------------------------------------

#[repr(C)]
struct ProcessEntry32W {
    dw_size: u32,
    cnt_usage: u32,
    th32_process_id: u32,
    th32_default_heap_id: usize, // ULONG_PTR
    th32_module_id: u32,
    cnt_threads: u32,
    th32_parent_process_id: u32,
    pc_pri_class_base: i32,
    dw_flags: u32,
    sz_exe_file: [u16; 260], // MAX_PATH
}

/// Contadores de memoria de proceso: layout EXACTO del ctypes de Python
/// (`PROCESS_MEMORY_COUNTERS_EX` en procesos.py). Ojo: `private_usage` queda
/// en el desplazamiento 64 (campo "PagefileUsage" real de la API a 56);
/// reproducir el struct de Python garantiza el mismo valor que muestra el
/// frontend (byte a byte con AAL).
#[repr(C)]
struct ProcessMemoryCountersEx {
    cb: u32,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool: usize,
    quota_paged_pool: usize,
    quota_peak_nonpaged_pool: usize,
    quota_nonpaged_pool: usize,
    pagefile_usage: usize,
    private_usage: usize, // offset 64 (como el struct de Python)
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct FileTime {
    dw_low_date_time: u32,
    dw_high_date_time: u32,
}

const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
const PROCESS_VM_READ: u32 = 0x0010;

#[link(name = "kernel32")]
extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, process_id: u32) -> *mut c_void;
    fn Process32FirstW(snapshot: *mut c_void, entry: *mut ProcessEntry32W) -> i32;
    fn Process32NextW(snapshot: *mut c_void, entry: *mut ProcessEntry32W) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn GetProcessTimes(
        process: *mut c_void,
        creation: *mut FileTime,
        exit: *mut FileTime,
        kernel: *mut FileTime,
        user: *mut FileTime,
    ) -> i32;
    fn GetSystemTimes(idle: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    /// Win10+: `K32GetProcessMemoryInfo` vive en kernel32.dll (como en Python).
    fn K32GetProcessMemoryInfo(
        process: *mut c_void,
        counters: *mut ProcessMemoryCountersEx,
        cb: u32,
    ) -> i32;
}

#[link(name = "psapi")]
extern "system" {
    /// Fallback por si K32GetProcessMemoryInfo no está (Windows viejo):
    /// `GetProcessMemoryInfo` del mismo psapi que usa Python.
    fn GetProcessMemoryInfo(
        process: *mut c_void,
        counters: *mut ProcessMemoryCountersEx,
        cb: u32,
    ) -> i32;
}

fn file_time_union(ft: FileTime) -> u64 {
    ((ft.dw_high_date_time as u64) << 32) | ft.dw_low_date_time as u64
}

// ---------------------------------------------------------------------------
// Estado global de CPU (delta entre peticiones), equivalente a `_cpu_snapshot`
// protegido por `_cpu_lock` en Python.
// ---------------------------------------------------------------------------

/// Snapshot CPU: (sys_ticks total, {pid: proc_ticks}).
type CpuSnapshot = (u64, HashMap<u32, u64>);

fn cpu_snapshot() -> &'static Mutex<Option<CpuSnapshot>> {
    static SNAPSHOT: OnceLock<Mutex<Option<CpuSnapshot>>> = OnceLock::new();
    SNAPSHOT.get_or_init(|| Mutex::new(None))
}

/// Tiempo total del sistema en 100 ns (kernel incluye idle), como
/// `GetSystemTimes()` de Python. `None` si la llamada falla.
fn system_ticks() -> Option<u64> {
    let mut idle = FileTime::default();
    let mut kernel = FileTime::default();
    let mut user = FileTime::default();
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return None;
    }
    Some(file_time_union(kernel) + file_time_union(user))
}

// ---------------------------------------------------------------------------
// Procesos protegidos y apps cerrables (contratos exactos de Python)
// ---------------------------------------------------------------------------

/// Procesos del sistema que nunca se terminan (nombres en minúsculas, igual
/// que `PROCESOS_PROTEGIDOS` de procesos.py).
pub const PROCESOS_PROTEGIDOS: [&str; 20] = [
    "system",
    "system idle process",
    "idle",
    "registry",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "services.exe",
    "lsass.exe",
    "winlogon.exe",
    "svchost.exe",
    "dwm.exe",
    "explorer.exe",
    "fontdrvhost.exe",
    "memory compression",
    "msmpeng.exe",
    "securityhealthservice.exe",
    "sihost.exe",
    "audiodg.exe",
    "ntoskrnl.exe",
];

fn protegido_por_nombre(nombre: &str) -> bool {
    PROCESOS_PROTEGIDOS.contains(&nombre.to_lowercase().as_str())
}

/// Catálogo de apps cerrables del asistente RAM (nombre -> etiqueta), igual
/// que `_APPS_CERRABLES` de procesos.py.
const APPS_CERRABLES: [(&str, &str); 20] = [
    ("chrome.exe", "Google Chrome"),
    ("msedge.exe", "Microsoft Edge"),
    ("brave.exe", "Brave Browser"),
    ("firefox.exe", "Mozilla Firefox"),
    ("opera.exe", "Opera"),
    ("discord.exe", "Discord"),
    ("spotify.exe", "Spotify"),
    ("steam.exe", "Steam"),
    ("steamwebhelper.exe", "Steam Web Helper"),
    ("epicgameslauncher.exe", "Epic Games Launcher"),
    ("teams.exe", "Microsoft Teams"),
    ("ms-teams.exe", "Microsoft Teams"),
    ("slack.exe", "Slack"),
    ("onedrive.exe", "Microsoft OneDrive"),
    ("code.exe", "Visual Studio Code"),
    ("whatsapp.exe", "WhatsApp"),
    ("telegram.exe", "Telegram"),
    ("obs64.exe", "OBS Studio"),
    ("wallpaper32.exe", "Wallpaper Engine"),
    ("wallpaper64.exe", "Wallpaper Engine"),
];

// ---------------------------------------------------------------------------
// RAM del sistema (GlobalMemoryStatusEx), igual que `_memoria_sistema()`
// ---------------------------------------------------------------------------

#[repr(C)]
struct MemoryStatusEx {
    dw_length: u32,
    dw_memory_load: u32,
    ull_total_phys: u64,
    ull_avail_phys: u64,
    ull_total_page_file: u64,
    ull_avail_page_file: u64,
    ull_total_virtual: u64,
    ull_avail_virtual: u64,
    ull_avail_ext_phys: u64,
}

#[link(name = "kernel32")]
extern "system" {
    fn GlobalMemoryStatusEx(info: *mut MemoryStatusEx) -> i32;
}

/// (total, disponible, dwMemoryLoad) con `GlobalMemoryStatusEx`; ceros si
/// falla (Python devuelve 0/0/0). Reutilizado por `diagnostico.rs`
/// (equivale a `_leer_ram()` de `core/diagnostico.py`).
pub(crate) fn memoria_sistema() -> (u64, u64, u64) {
    let mut info = MemoryStatusEx {
        dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
        dw_memory_load: 0,
        ull_total_phys: 0,
        ull_avail_phys: 0,
        ull_total_page_file: 0,
        ull_avail_page_file: 0,
        ull_total_virtual: 0,
        ull_avail_virtual: 0,
        ull_avail_ext_phys: 0,
    };
    if unsafe { GlobalMemoryStatusEx(&mut info) } == 0 {
        return (0, 0, 0);
    }
    (
        info.ull_total_phys,
        info.ull_avail_phys,
        info.dw_memory_load as u64,
    )
}

// ---------------------------------------------------------------------------
// Recolección de procesos
// ---------------------------------------------------------------------------

/// Proceso individual antes de agrupar/filtrar.
struct ProcesoMuestra {
    pid: u32,
    nombre: String,
    ram_bytes: u64,
    privado_bytes: u64,
    proc_ticks: Option<u64>,
}

/// Recolecta TODOS los procesos activos con Toolhelp32 + psapi + GetProcessTimes.
/// `mapa_ticks` sale con los ticks de CPU por pid para el snapshot global.
fn recolectar_procesos() -> (Vec<ProcesoMuestra>, Option<u64>, HashMap<u32, u64>, u32) {
    let pid_propio = std::process::id();
    let mut muestras: Vec<ProcesoMuestra> = Vec::new();
    let mut mapa_ticks: HashMap<u32, u64> = HashMap::new();

    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot.is_null() || snapshot == usize::MAX as *mut c_void {
            return (muestras, system_ticks(), mapa_ticks, pid_propio);
        }

        let mut entrada = ProcessEntry32W {
            dw_size: std::mem::size_of::<ProcessEntry32W>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0; 260],
        };

        if Process32FirstW(snapshot, &mut entrada) != 0 {
            loop {
                let pid = entrada.th32_process_id;
                let nombre = {
                    let fin = entrada
                        .sz_exe_file
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entrada.sz_exe_file.len());
                    String::from_utf16_lossy(&entrada.sz_exe_file[..fin])
                };

                let mut ram_bytes = 0u64;
                let mut privado_bytes = 0u64;
                let mut proc_ticks: Option<u64> = None;

                // OpenProcess con permisos limitados; fallback a completos.
                let mut handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                if handle.is_null() {
                    handle = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid);
                }
                if !handle.is_null() {
                    // RAM: WorkingSetSize + PrivateUsage (struct de Python).
                    let mut counters = ProcessMemoryCountersEx {
                        cb: std::mem::size_of::<ProcessMemoryCountersEx>() as u32,
                        page_fault_count: 0,
                        peak_working_set_size: 0,
                        working_set_size: 0,
                        quota_peak_paged_pool: 0,
                        quota_paged_pool: 0,
                        quota_peak_nonpaged_pool: 0,
                        quota_nonpaged_pool: 0,
                        pagefile_usage: 0,
                        private_usage: 0,
                    };
                    let mut ok = K32GetProcessMemoryInfo(handle, &mut counters, counters.cb);
                    if ok == 0 {
                        ok = GetProcessMemoryInfo(handle, &mut counters, counters.cb);
                    }
                    if ok != 0 {
                        ram_bytes = counters.working_set_size as u64;
                        privado_bytes = counters.private_usage as u64;
                    }

                    // Ticks de CPU: kernel + user de GetProcessTimes.
                    let mut creation = FileTime::default();
                    let mut exit = FileTime::default();
                    let mut kernel = FileTime::default();
                    let mut user = FileTime::default();
                    if GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user)
                        != 0
                    {
                        let k_val = file_time_union(kernel);
                        let u_val = file_time_union(user);
                        mapa_ticks.insert(pid, k_val + u_val);
                        proc_ticks = Some(k_val + u_val);
                    }

                    CloseHandle(handle);
                }

                muestras.push(ProcesoMuestra {
                    pid,
                    nombre,
                    ram_bytes,
                    privado_bytes,
                    proc_ticks,
                });

                if Process32NextW(snapshot, &mut entrada) == 0 {
                    break;
                }
            }
        }

        CloseHandle(snapshot);
    }

    let sys_ticks = system_ticks();
    (muestras, sys_ticks, mapa_ticks, pid_propio)
}

/// Un proceso ya calculado (salida de `obtener_procesos`, crudo o agrupado).
struct ProcesoJson {
    nombre: String,
    pid: u32,
    pids: Vec<u32>,
    instancias: usize,
    ram_bytes: u64,
    privado_bytes: u64,
    cpu_pct: f64,
    protegido: bool,
    terminable: bool,
}

impl ProcesoJson {
    fn a_json(&self) -> Value {
        json!({
            "nombre": self.nombre,
            "pid": self.pid,
            "pids": self.pids,
            "instancias": self.instancias,
            "ram_bytes": self.ram_bytes,
            "privado_bytes": self.privado_bytes,
            "cpu_pct": self.cpu_pct,
            "protegido": self.protegido,
            "terminable": self.terminable,
        })
    }
}

/// `obtener_procesos(limite, agrupar)`: devuelve (procesos_json, asistente_ram,
/// total_procesos). `limite` ya viene saneado (1..100); `agrupar` decide si se
/// fusionan las instancias por nombre.
pub fn obtener_procesos(limite: usize, agrupar: bool) -> (Value, Value, usize) {
    let (mut muestras, mut sys_ticks, mut mapa_ticks, pid_propio) = recolectar_procesos();

    // ---- delta de CPU entre peticiones ------------------------------------
    // Base = snapshot global guardado (equivalente a `_cpu_snapshot` +
    // `_cpu_lock` de Python). Primera lectura (global vacío): doble muestreo
    // controlado (~400 ms) para que la primera petición ya muestre el cpu_pct
    // real en vez de 0.0 — la primera recolección queda como base y la
    // segunda es la que se muestra. Corre en hilo bloqueante (`bloqueante`),
    // así que la espera no toca el runtime async.
    let mut prev: Option<CpuSnapshot> = cpu_snapshot().lock().map(|g| g.clone()).unwrap_or(None);
    if prev.is_none() && sys_ticks.is_some() {
        let base = (sys_ticks.unwrap(), mapa_ticks.clone());
        std::thread::sleep(Duration::from_millis(400));
        let (m2, s2, map2, _) = recolectar_procesos();
        prev = Some(base);
        muestras = m2;
        sys_ticks = s2.or(sys_ticks);
        mapa_ticks = map2;
    }
    if let Some(ticks) = sys_ticks {
        let mut guard = cpu_snapshot().lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some((ticks, mapa_ticks));
    }
    let sys_delta = match (sys_ticks, prev.as_ref().map(|s| s.0)) {
        (Some(n), Some(p)) => n.saturating_sub(p),
        _ => 0,
    };

    // ---- cpu_pct por pid (primera muestra o sin previo => 0.0) ------------
    let mut cpu_por_pid: HashMap<u32, f64> = HashMap::new();
    if sys_delta > 0 {
        if let Some((_, prev_mapa)) = prev.as_ref() {
            for m in muestras.iter() {
                if let (Some(actual), Some(anterior)) =
                    (m.proc_ticks, prev_mapa.get(&m.pid).copied())
                {
                    let delta = actual.saturating_sub(anterior);
                    let pct = (delta as f64 / sys_delta as f64) * 100.0;
                    cpu_por_pid.insert(m.pid, pct.clamp(0.0, 100.0));
                } else {
                    cpu_por_pid.insert(m.pid, 0.0);
                }
            }
        }
    }

    // ---- asistente RAM: analiza TODOS los procesos (antes de recortar) ----
    let (ram_total, ram_disponible, ram_pct) = memoria_sistema();
    let asistente = asistente_ram(&muestras, ram_total, ram_disponible, ram_pct);

    // ---- construcción de las filas -----------------------------------------
    let (filas, total_procesos) = construir_filas(&muestras, &cpu_por_pid, agrupar, pid_propio);
    let procesos: Vec<Value> = filas.iter().take(limite).map(ProcesoJson::a_json).collect();

    (json!(procesos), asistente, total_procesos)
}

/// Construye las filas de salida (crudas o agrupadas por nombre) a partir de
/// las muestras y los cpu_pct por pid. Orden: (-ram_bytes, -cpu_pct,
/// nombre.lower()) — estable como sorted() de Python. Devuelve (filas,
/// total_procesos = nº de procesos crudos, como len(procesos_raw) de Python).
fn construir_filas(
    muestras: &[ProcesoMuestra],
    cpu_por_pid: &HashMap<u32, f64>,
    agrupar: bool,
    pid_propio: u32,
) -> (Vec<ProcesoJson>, usize) {
    let mut filas: Vec<ProcesoJson> = Vec::new();
    if agrupar {
        // nombre_lower -> lista de índices de muestras
        let mut por_nombre: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, m) in muestras.iter().enumerate() {
            por_nombre
                .entry(m.nombre.to_lowercase())
                .or_default()
                .push(i);
        }
        for (_nombre_lower, idxs) in por_nombre {
            let primera = &muestras[idxs[0]];
            let mut pids: Vec<u32> = idxs.iter().map(|&i| muestras[i].pid).collect();
            pids.sort_unstable();
            let ram_total_inst: u64 = idxs.iter().map(|&i| muestras[i].ram_bytes).sum();
            let privado_total_inst: u64 = idxs.iter().map(|&i| muestras[i].privado_bytes).sum();
            let cpu_suma: f64 = idxs
                .iter()
                .map(|&i| cpu_por_pid.get(&muestras[i].pid).copied().unwrap_or(0.0))
                .sum();
            let instancias = idxs.len();
            let protegido =
                instancias_protegidas(muestras, &idxs, primera.nombre.to_lowercase(), pid_propio);
            filas.push(ProcesoJson {
                nombre: primera.nombre.clone(),
                pid: primera.pid,
                instancias,
                pids,
                ram_bytes: ram_total_inst,
                privado_bytes: privado_total_inst,
                // suma redondeada a 1 decimal (como round(...,1) de Python)
                cpu_pct: redondear_1_decimal(cpu_suma),
                protegido,
                terminable: !protegido,
            });
        }
    } else {
        for m in muestras.iter() {
            let nombre_lower = m.nombre.to_lowercase();
            let protegido =
                protegido_por_nombre(&nombre_lower) || m.pid <= 4 || m.pid == pid_propio;
            filas.push(ProcesoJson {
                nombre: m.nombre.clone(),
                pid: m.pid,
                pids: vec![m.pid],
                instancias: 1,
                ram_bytes: m.ram_bytes,
                privado_bytes: m.privado_bytes,
                cpu_pct: redondear_1_decimal(cpu_por_pid.get(&m.pid).copied().unwrap_or(0.0)),
                protegido,
                terminable: !protegido,
            });
        }
    }

    // Orden: (-ram_bytes, -cpu_pct, nombre.lower()) — estable como sorted() de Python.
    filas.sort_by(|a, b| {
        b.ram_bytes
            .cmp(&a.ram_bytes)
            .then(
                b.cpu_pct
                    .partial_cmp(&a.cpu_pct)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
            .then(a.nombre.to_lowercase().cmp(&b.nombre.to_lowercase()))
    });

    let total_procesos = muestras.len(); // processes crudos, como len(procesos_raw)
    (filas, total_procesos)
}

/// Redondeo a 1 decimal igual que `round(x, 1)` de CPython (empates al valor
/// par): se formatea con `{:.1}` (round-half-to-even de Rust) y se reparsea.
fn redondear_1_decimal(x: f64) -> f64 {
    format!("{:.1}", x).parse::<f64>().unwrap_or(x)
}

/// ¿El grupo está protegido? Nombre en `PROCESOS_PROTEGIDOS` o ALGÚN pid
/// <= 4 o == pid propio (como `obtener_procesos` de Python).
fn instancias_protegidas(
    muestras: &[ProcesoMuestra],
    idxs: &[usize],
    nombre_lower: String,
    pid_propio: u32,
) -> bool {
    if protegido_por_nombre(&nombre_lower) {
        return true;
    }
    idxs.iter().any(|&i| {
        let pid = muestras[i].pid;
        pid <= 4 || pid == pid_propio
    })
}

/// Candidato del asistente RAM (nombre en minúsculas como clave).
#[derive(Clone)]
struct Candidato {
    clave: String,
    etiqueta: &'static str,
    ram_bytes: u64,
    instancias: usize,
    pids: Vec<u32>,
}

/// Asistente «Preparar RAM para IA / Juego»: candidatos cerrables del catálogo
/// con RAM recuperable, ordenados por ram_bytes desc (contrato de Python).
fn asistente_ram(
    muestras: &[ProcesoMuestra],
    ram_total: u64,
    ram_disponible: u64,
    ram_pct: u64,
) -> Value {
    let mut mapa: HashMap<String, Candidato> = HashMap::new();
    for m in muestras {
        let nombre_lower = m.nombre.to_lowercase();
        if let Some((_, etiqueta)) = APPS_CERRABLES.iter().find(|(n, _)| *n == nombre_lower) {
            let entrada = mapa
                .entry(nombre_lower.clone())
                .or_insert_with(|| Candidato {
                    clave: nombre_lower,
                    etiqueta,
                    ram_bytes: 0,
                    instancias: 0,
                    pids: Vec::new(),
                });
            entrada.ram_bytes += m.ram_bytes;
            entrada.instancias += 1;
            entrada.pids.push(m.pid);
        }
    }

    let recuperable: u64 = mapa.values().map(|c| c.ram_bytes).sum();
    let disponible_estimada = ram_total.min(ram_disponible.saturating_add(recuperable));

    let mut candidatos: Vec<Candidato> = mapa.into_values().collect();
    candidatos.sort_by_key(|a| std::cmp::Reverse(a.ram_bytes));

    json!({
        "ram_total_bytes": ram_total,
        "ram_disponible_bytes": ram_disponible,
        "ram_pct": ram_pct,
        "recuperable_bytes": recuperable,
        "ram_disponible_estimada_bytes": disponible_estimada,
        "candidatos": candidatos.iter().map(|c| json!({
            "nombre": c.clave,
            "etiqueta": c.etiqueta,
            "ram_bytes": c.ram_bytes,
            "instancias": c.instancias,
            "pids": c.pids,
        })).collect::<Vec<_>>(),
    })
}

// ---------------------------------------------------------------------------
// Terminación de procesos
// ---------------------------------------------------------------------------

/// Caracteres prohibidos en nombres de proceso (inyección de comandos).
const CARACTERES_PROHIBIDOS: [char; 14] = [
    '/', '\\', ':', ';', '&', '|', '<', '>', '"', '\'', '`', '\n', '\r', '\0',
];

/// Resultado de `terminar_proceso`, equivalente a las excepciones de Python:
/// `Ok(mensaje)` 200, `Err(codigo, protegido, mensaje)`.
pub fn terminar_proceso(
    pid: Option<i64>,
    nombre: Option<&str>,
) -> Result<String, (u16, bool, String)> {
    // ---- sin pid ni nombre --------------------------------------------------
    if pid.is_none() && nombre.is_none() {
        return Err((400, false, "Falta el PID o el nombre del proceso".into()));
    }

    let pid_propio = std::process::id();

    // ---- validaciones de pid (bloque completo, como en Python) --------------
    if let Some(p) = pid {
        if p <= 4 {
            return Err((403, true, "PID protegido (<= 4)".into()));
        }
        if p as u32 == pid_propio {
            return Err((403, true, "No se puede terminar el proceso actual".into()));
        }
        // Si no se indicó nombre explícito, verificar el ejecutable real del PID.
        if let Some(nombre_real) = nombre_por_pid(p as u32) {
            if protegido_por_nombre(nombre_real.trim()) {
                return Err((
                    403,
                    true,
                    format!("Proceso del sistema protegido: {nombre_real}"),
                ));
            }
        }
        // Subprocesos WebView2 HIJOS del proceso actual: terminarlos dejaría
        // la ventana de DSTForge sin renderizador (403 protegido).
        if es_hijo_webview2_propio(p as u32, pid_propio) {
            return Err((
                403,
                true,
                "Subproceso WebView2 de DSTForge (protegido)".into(),
            ));
        }
    }

    // ---- validaciones de nombre ---------------------------------------------
    let nombre = nombre.map(str::trim).filter(|s| !s.is_empty());
    if let Some(n) = nombre {
        if n.contains("..") || n.chars().any(|c| CARACTERES_PROHIBIDOS.contains(&c)) {
            return Err((
                400,
                false,
                "Nombre de proceso no válido (contiene caracteres prohibidos)".into(),
            ));
        }
        if protegido_por_nombre(n) {
            return Err((403, true, format!("Proceso protegido: {n}")));
        }
    }

    // ---- terminación nativa Win32 (OpenProcess + TerminateProcess) ----------
    let (resultado, detalle_log) = if let Some(p) = pid {
        (
            terminar_por_pid(p as u32),
            format!("TerminateProcess PID {p}"),
        )
    } else {
        let n = nombre.unwrap_or("");
        (terminar_por_nombre(n), format!("TerminateProcess IM {n}"))
    };

    match resultado {
        Ok(()) => {
            // Auditoría: dstforge_log.txt, mismo formato que Python.
            api_common::escribir_log(&[format!(
                "[{}] PROCESO | {detalle_log} | ok=True",
                api_common::marca_local()
            )]);
            Ok("Proceso terminado correctamente".to_string())
        }
        Err(detalle) => Err((500, false, detalle.chars().take(240).collect())),
    }
}

/// Termina un proceso concreto por PID usando Win32 nativo:
/// `OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE)` + `TerminateProcess`
/// + `WaitForSingleObject(5000 ms)` con cierre RAII del `HANDLE`.
#[cfg(windows)]
fn terminar_por_pid(pid: u32) -> Result<(), String> {
    use windows::Win32::Foundation::{
        CloseHandle as WinCloseHandle, ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, HANDLE,
        WIN32_ERROR,
    };
    use windows::Win32::System::Threading::{
        OpenProcess as WinOpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
        PROCESS_TERMINATE,
    };

    struct ProcHandle(HANDLE);
    impl Drop for ProcHandle {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = WinCloseHandle(self.0);
                }
            }
        }
    }

    let handle = unsafe { WinOpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) }
        .map(ProcHandle)
        .map_err(|e| match WIN32_ERROR::from_error(&e) {
            Some(ERROR_ACCESS_DENIED) => {
                "Permiso denegado (requiere administrador o proceso protegido)".to_string()
            }
            Some(ERROR_INVALID_PARAMETER) => "Proceso no encontrado".to_string(),
            _ => format!("No se pudo abrir el proceso (PID {pid}): {e}")
                .chars()
                .take(240)
                .collect(),
        })?;

    unsafe { TerminateProcess(handle.0, 1) }.map_err(|e| match WIN32_ERROR::from_error(&e) {
        Some(ERROR_ACCESS_DENIED) => {
            "Permiso denegado (requiere administrador o proceso protegido)".to_string()
        }
        _ => format!("No se pudo terminar el proceso (PID {pid}): {e}")
            .chars()
            .take(240)
            .collect(),
    })?;

    unsafe {
        let _ = WaitForSingleObject(handle.0, 5000);
    }
    Ok(())
}

#[cfg(not(windows))]
fn terminar_por_pid(_pid: u32) -> Result<(), String> {
    Err("Terminación nativa de procesos no disponible en esta plataforma".to_string())
}

/// Recorre un snapshot Toolhelp32, recopila todos los PIDs cuya imagen coincida
/// con `nombre` (case-insensitive, excluyendo `pid_propio`, `pid <= 4`,
/// protegidos e hijos WebView2 propios) y los termina con [`terminar_por_pid`].
fn terminar_por_nombre(nombre: &str) -> Result<(), String> {
    let pid_propio = std::process::id();
    let mut mapa: HashMap<u32, (String, u32)> = HashMap::new();

    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot.is_null() || snapshot == usize::MAX as *mut c_void {
            return Err("No se pudo enumerar los procesos en ejecución".to_string());
        }
        let mut entrada = ProcessEntry32W {
            dw_size: std::mem::size_of::<ProcessEntry32W>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0; 260],
        };
        if Process32FirstW(snapshot, &mut entrada) != 0 {
            loop {
                let fin = entrada
                    .sz_exe_file
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entrada.sz_exe_file.len());
                let exe = String::from_utf16_lossy(&entrada.sz_exe_file[..fin]);
                mapa.insert(
                    entrada.th32_process_id,
                    (exe, entrada.th32_parent_process_id),
                );
                if Process32NextW(snapshot, &mut entrada) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
    }

    let pids: Vec<u32> = mapa
        .iter()
        .filter_map(|(&pid, (exe, _))| {
            if pid <= 4 || pid == pid_propio {
                return None;
            }
            if !exe.eq_ignore_ascii_case(nombre) {
                return None;
            }
            if protegido_por_nombre(exe.trim()) {
                return None;
            }
            if es_hijo_webview2_en_mapa(pid, pid_propio, &mapa) {
                return None;
            }
            Some(pid)
        })
        .collect();

    if pids.is_empty() {
        return Err("No se encontró ningún proceso en ejecución con ese nombre".to_string());
    }

    let mut terminados = 0usize;
    let mut primer_error: Option<String> = None;
    for pid in pids {
        match terminar_por_pid(pid) {
            Ok(()) => terminados += 1,
            Err(e) => {
                if primer_error.is_none() {
                    primer_error = Some(e);
                }
            }
        }
    }

    if let Some(err) = primer_error {
        if terminados == 0 || err != "Proceso no encontrado" {
            return Err(err.chars().take(240).collect());
        }
    }
    Ok(())
}

/// Comprueba sobre un mapa Toolhelp32 ya capturado si `pid_destino` es un
/// subproceso `msedgewebview2.exe` descendiente de `pid_propio`.
fn es_hijo_webview2_en_mapa(
    pid_destino: u32,
    pid_propio: u32,
    mapa: &HashMap<u32, (String, u32)>,
) -> bool {
    let Some((nombre_destino, _)) = mapa.get(&pid_destino) else {
        return false;
    };
    if !nombre_destino.eq_ignore_ascii_case("msedgewebview2.exe") {
        return false;
    }
    let mut actual = pid_destino;
    for _ in 0..32 {
        let Some((_, padre)) = mapa.get(&actual) else {
            return false;
        };
        if *padre == pid_propio {
            return true;
        }
        if *padre == 0 || *padre == actual {
            return false;
        }
        actual = *padre;
    }
    false
}

/// Nombre del proceso (imagen) de un pid vía Toolhelp32; `None` si no existe.
fn nombre_por_pid(pid: u32) -> Option<String> {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot.is_null() || snapshot == usize::MAX as *mut c_void {
            return None;
        }
        let mut entrada = ProcessEntry32W {
            dw_size: std::mem::size_of::<ProcessEntry32W>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0; 260],
        };
        let mut encontrado = None;
        if Process32FirstW(snapshot, &mut entrada) != 0 {
            loop {
                if entrada.th32_process_id == pid {
                    let fin = entrada
                        .sz_exe_file
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entrada.sz_exe_file.len());
                    let nombre = String::from_utf16_lossy(&entrada.sz_exe_file[..fin]);
                    // Cadena vacía => None (como `str(...) or None` de Python).
                    encontrado = if nombre.is_empty() {
                        None
                    } else {
                        Some(nombre)
                    };
                    break;
                }
                if Process32NextW(snapshot, &mut entrada) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
        encontrado
    }
}

/// ¿`pid_destino` es un subprocesso `msedgewebview2.exe` DESCENDIENTE del
/// proceso actual? Protege los procesos WebView2 de la propia app: si DSTForge
/// los termina, la ventana se queda sin renderizador/GPU. Recorre la cadena
/// de padres en un único snapshot Toolhelp32 (tope 32 niveles: las cadenas
/// WebView2 son cortas y el tope corta ciclos por pid reutilizado).
fn es_hijo_webview2_propio(pid_destino: u32, pid_propio: u32) -> bool {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot.is_null() || snapshot == usize::MAX as *mut c_void {
            return false;
        }
        // Mapa pid -> (nombre, pid padre) en una sola pasada.
        let mut mapa: HashMap<u32, (String, u32)> = HashMap::new();
        let mut entrada = ProcessEntry32W {
            dw_size: std::mem::size_of::<ProcessEntry32W>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0; 260],
        };
        if Process32FirstW(snapshot, &mut entrada) != 0 {
            loop {
                let nombre = {
                    let fin = entrada
                        .sz_exe_file
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entrada.sz_exe_file.len());
                    String::from_utf16_lossy(&entrada.sz_exe_file[..fin])
                };
                mapa.insert(
                    entrada.th32_process_id,
                    (nombre, entrada.th32_parent_process_id),
                );
                if Process32NextW(snapshot, &mut entrada) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);

        // El destino debe SER msedgewebview2.exe…
        let Some((nombre_destino, _)) = mapa.get(&pid_destino) else {
            return false;
        };
        if !nombre_destino.eq_ignore_ascii_case("msedgewebview2.exe") {
            return false;
        }
        // …y tener al proceso actual como ancestro directo o indirecto.
        let mut actual = pid_destino;
        for _ in 0..32 {
            let Some((_, padre)) = mapa.get(&actual) else {
                return false;
            };
            if *padre == pid_propio {
                return true;
            }
            if *padre == 0 || *padre == actual {
                return false;
            }
            actual = *padre;
        }
        false
    }
}

// ---------------------------------------------------------------------------
// Servicios clave (PowerShell, igual que listar_servicios_clave de Python)
// ---------------------------------------------------------------------------

/// Definición de un servicio clave: (nombre, etiqueta, reiniciable, nota).
/// Orden idéntico a `SERVICIOS_CLAVE` de procesos.py (dict con orden de inserción).
const SERVICIOS_CLAVE: [(&str, &str, bool, Option<&str>); 6] = [
    ("Spooler", "Cola de impresión", true, None),
    ("Audiosrv", "Audio de Windows", true, None),
    ("WSearch", "Windows Search", true, None),
    ("wuauserv", "Windows Update", true, None),
    (
        "Dnscache",
        "Cliente DNS",
        false,
        Some("Windows protege el reinicio de este servicio"),
    ),
    ("bthserv", "Soporte Bluetooth", true, None),
];

/// `_ESTADO_SERVICIO_MAP`: el `Status` de Get-Service a veces llega serializado
/// como entero (1..7); se mapea al nombre en inglés.
fn estado_servicio_raw(raw: &str) -> String {
    match raw {
        "1" => "Stopped".to_string(),
        "2" => "StartPending".to_string(),
        "3" => "StopPending".to_string(),
        "4" => "Running".to_string(),
        "5" => "ContinuePending".to_string(),
        "6" => "PausePending".to_string(),
        "7" => "Paused".to_string(),
        otro => otro.to_string(), // ya viene como texto ("Running", …)
    }
}

/// Traducción al español de los estados (`estado_es` de Python).
fn estado_es(estado: &str) -> String {
    match estado {
        "Running" => "En ejecución".to_string(),
        "Stopped" => "Detenido".to_string(),
        "Paused" => "Pausado".to_string(),
        "StartPending" => "Iniciando".to_string(),
        "StopPending" => "Deteniendo".to_string(),
        s if !s.is_empty() => s.to_string(),
        _ => "Desconocido".to_string(),
    }
}

/// `_TIPO_INICIO_MAP`: `StartType` serializado como entero (0..4) a nombre.
fn tipo_inicio_raw(raw: &str) -> String {
    match raw {
        "0" => "Boot".to_string(),
        "1" => "System".to_string(),
        "2" => "Automatic".to_string(),
        "3" => "Manual".to_string(),
        "4" => "Disabled".to_string(),
        otro => otro.to_string(), // ya viene como texto ("Automatic", …)
    }
}

/// `listar_servicios_clave()`: consulta los 6 servicios clave vía Win32 SCM
/// nativo (`win_scm::consultar_servicios`). Devuelve `(valor_json, admin)`.
/// Nunca lanza.
pub fn listar_servicios_clave() -> (Value, bool) {
    let admin = config::es_admin();
    let nombres: Vec<&str> = SERVICIOS_CLAVE.iter().map(|s| s.0).collect();

    let infos = match crate::win_scm::consultar_servicios(&nombres) {
        Ok(v) => v,
        Err(e) => {
            return (
                json!({
                    "ok": false,
                    "admin": admin,
                    "servicios": [],
                    "error": format!("No se pudieron consultar los servicios: {e}"),
                }),
                admin,
            );
        }
    };

    let mut servicios: Vec<Value> = Vec::with_capacity(infos.len());
    for svc in infos {
        let Some(&(nombre, etiqueta, reiniciable, nota)) = SERVICIOS_CLAVE
            .iter()
            .find(|(n, _, _, _)| n.eq_ignore_ascii_case(svc.nombre.trim()))
        else {
            continue;
        };
        let display_name = {
            let trimmed = svc.display_name.trim();
            if trimmed.is_empty() {
                etiqueta
            } else {
                trimmed
            }
        };
        let estado_num_str = svc.estado_num.to_string();
        let estado = estado_servicio_raw(&estado_num_str);
        let inicio_num_str = svc.tipo_inicio_num.to_string();
        servicios.push(json!({
            "nombre": nombre,
            "etiqueta": etiqueta,
            "descripcion": display_name,
            "estado": estado,
            "estado_es": estado_es(&estado),
            "tipo_inicio": tipo_inicio_raw(&inicio_num_str),
            "reiniciable": reiniciable,
            "nota": nota,
        }));
    }

    (
        json!({
            "ok": true,
            "admin": admin,
            "servicios": servicios,
            "error": null,
        }),
        admin,
    )
}

/// ¿Nombre de servicio válido? Solo `[A-Za-z0-9_.-]` (sin espacios ni
/// metacarácteres). El catálogo de `SERVICIOS_CLAVE` ya filtra los nombres,
/// pero esta validación es defensa adicional frente a inyección en el script
/// de PowerShell (`Restart-Service -Name '...'`).
fn nombre_servicio_valido(nombre: &str) -> bool {
    !nombre.is_empty()
        && nombre
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// `reiniciar_servicio(nombre, admin)`: reinicio con las mismas validaciones
/// y respuestas que `reiniciar_servicio_clave` de Python. El nombre debe
/// coincidir EXACTO (case-sensitive) con el catálogo.
pub fn reiniciar_servicio(nombre: &str, admin: bool) -> Result<String, (u16, String)> {
    if !nombre_servicio_valido(nombre) {
        return Err((400, format!("Servicio no válido: {nombre}")));
    }
    let info = match SERVICIOS_CLAVE.iter().find(|s| s.0 == nombre) {
        Some(info) => info,
        None => return Err((400, format!("Servicio no válido: {nombre}"))),
    };
    let (_, _, reiniciable, nota) = *info;
    if !reiniciable {
        return Err((
            403,
            nota.unwrap_or("Este servicio no se puede reiniciar")
                .to_string(),
        ));
    }
    if !admin {
        return Err((403, "Se requieren privilegios de administrador".to_string()));
    }

    match crate::win_scm::reiniciar_servicio(nombre, Duration::from_secs(60)) {
        Ok(()) => {
            // Auditar la acción, mismo formato que Python.
            api_common::escribir_log(&[format!(
                "[{}] SERVICIO | Restart-Service {nombre} | ok=True",
                api_common::marca_local()
            )]);
            Ok(format!("Servicio {nombre} reiniciado correctamente"))
        }
        Err(e) => {
            let recortado: String = e.chars().take(240).collect();
            Err((
                500,
                format!("No se pudo reiniciar el servicio: {recortado}"),
            ))
        }
    }
}

// ---------------------------------------------------------------------------
// Handlers HTTP (contratos exactos de AAL/static/app.js)
// ---------------------------------------------------------------------------

/// `GET /api/sistema/procesos?limite=25&agrupar=true`.
pub async fn api_procesos(
    axum::extract::RawQuery(query): axum::extract::RawQuery,
) -> axum::response::Response {
    let params = api_common::parse_query(query.as_deref());
    let limite = params
        .get("limite")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(25)
        .clamp(1, 100) as usize;
    let agrupar = params
        .get("agrupar")
        .map(|v| v == "true" || v == "1")
        .unwrap_or(true);

    match api_common::bloqueante(move || obtener_procesos(limite, agrupar)).await {
        Ok((procesos, asistente, total)) => api_common::json_resp(json!({
            "ok": true,
            "agrupado": agrupar,
            "total_procesos": total,
            "procesos": procesos,
            "asistente_ram": asistente,
            "error": null,
        })),
        Err(e) => api_common::json_error(500, &format!("No se pudieron listar los procesos: {e}")),
    }
}

/// `POST /api/sistema/procesos/terminar` `{pid?, nombre?}` + CSRF.
pub async fn api_terminar(
    axum::extract::State(estado): axum::extract::State<
        std::sync::Arc<crate::server::EstadoServidor>,
    >,
    headers: axum::http::HeaderMap,
    body: String,
) -> axum::response::Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let valor = api_common::cuerpo_json(&body);

    // pid: debe ser entero (bool en JSON no cuenta, como isinstance de Python).
    let pid = match valor.get("pid") {
        None | Some(Value::Null) => None,
        Some(Value::Number(n)) => match n.as_i64() {
            Some(p) => Some(p),
            None => return api_common::json_error(400, "PID no válido"),
        },
        Some(_) => return api_common::json_error(400, "PID no válido"),
    };
    let nombre = match valor.get("nombre") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => None,
    };

    match api_common::bloqueante(move || terminar_proceso(pid, nombre.as_deref())).await {
        Ok(Ok(mensaje)) => api_common::json_resp(json!({
            "ok": true,
            "mensaje": mensaje,
        })),
        Ok(Err((codigo, protegido, mensaje))) => {
            if codigo == 403 && protegido {
                api_common::json_resp_codigo(
                    403,
                    json!({ "ok": false, "protegido": true, "error": mensaje }),
                )
            } else {
                api_common::json_resp_codigo(codigo, json!({ "ok": false, "error": mensaje }))
            }
        }
        Err(e) => api_common::json_error(500, &format!("No se pudo terminar el proceso: {e}")),
    }
}

/// `GET /api/sistema/servicios`.
pub async fn api_servicios() -> axum::response::Response {
    match api_common::bloqueante(listar_servicios_clave).await {
        Ok((valor, _)) => api_common::json_resp(valor),
        Err(e) => api_common::json_error(500, &format!("No se pudieron listar los servicios: {e}")),
    }
}

/// `POST /api/sistema/servicios/reiniciar` `{nombre}` + CSRF.
pub async fn api_reiniciar_servicio(
    axum::extract::State(estado): axum::extract::State<
        std::sync::Arc<crate::server::EstadoServidor>,
    >,
    headers: axum::http::HeaderMap,
    body: String,
) -> axum::response::Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let valor = api_common::cuerpo_json(&body);
    let nombre = valor
        .get("nombre")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let admin = config::es_admin();

    match api_common::bloqueante(move || reiniciar_servicio(&nombre, admin)).await {
        Ok(Ok(mensaje)) => api_common::json_resp(json!({
            "ok": true,
            "mensaje": mensaje,
        })),
        Ok(Err((codigo, mensaje))) => {
            api_common::json_resp_codigo(codigo, json!({ "ok": false, "error": mensaje }))
        }
        Err(e) => api_common::json_error(500, &format!("No se pudo reiniciar el servicio: {e}")),
    }
}

// ---------------------------------------------------------------------------
// Pruebas unitarias (lógica pura: agrupación, protecciones, validaciones)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Muestra de proceso de prueba (sin FFI).
    fn muestra(pid: u32, nombre: &str, ram: u64) -> ProcesoMuestra {
        ProcesoMuestra {
            pid,
            nombre: nombre.to_string(),
            ram_bytes: ram,
            privado_bytes: ram / 2,
            proc_ticks: None,
        }
    }

    #[test]
    fn agrupar_fusiona_instancias_y_suma_ram() {
        let muestras = vec![
            muestra(100, "notepad.exe", 50_000_000),
            muestra(200, "NOTEPAD.EXE", 30_000_000), // misma imagen, otro caso
            muestra(300, "chrome.exe", 900_000_000),
        ];
        let mut cpu = HashMap::new();
        cpu.insert(100, 1.0);
        cpu.insert(200, 2.5);
        let (filas, total) = construir_filas(&muestras, &cpu, true, 999_999);
        assert_eq!(total, 3, "total = procesos crudos");
        assert_eq!(filas.len(), 2, "notepad fusionado + chrome");
        // Orden: -ram_bytes => chrome (900M) primero.
        assert_eq!(filas[0].nombre, "chrome.exe");
        assert_eq!(filas[0].instancias, 1);
        let nota = filas.iter().find(|f| f.nombre == "notepad.exe").unwrap();
        assert_eq!(nota.instancias, 2);
        assert_eq!(nota.pids, vec![100, 200], "pids ordenados");
        assert_eq!(nota.ram_bytes, 80_000_000, "RAM sumada");
        assert_eq!(nota.cpu_pct, 3.5, "cpu_pct sumado redondeado");
        assert!(nota.terminable);
    }

    #[test]
    fn sin_agrupar_mantiene_una_fila_por_proceso() {
        let muestras = vec![
            muestra(100, "notepad.exe", 10),
            muestra(200, "notepad.exe", 20),
        ];
        let (filas, total) = construir_filas(&muestras, &HashMap::new(), false, 999_999);
        assert_eq!(total, 2);
        assert_eq!(filas.len(), 2);
        assert!(filas.iter().all(|f| f.instancias == 1));
    }

    #[test]
    fn nombres_criticos_son_protegidos_sin_importar_mayusculas() {
        for nombre in ["svchost.exe", "SVCHOST.EXE", "System", "Memory Compression"] {
            assert!(
                protegido_por_nombre(nombre),
                "{nombre} debe estar protegido"
            );
        }
        assert!(!protegido_por_nombre("notepad.exe"));
        assert!(!protegido_por_nombre("chrome.exe"));
    }

    #[test]
    fn grupo_con_pid_critico_o_propio_es_protegido() {
        let muestras = vec![muestra(4, "algo.exe", 1), muestra(500, "otro.exe", 2)];
        // PID 4 (System) dentro del grupo => todo el grupo protegido.
        assert!(instancias_protegidas(
            &muestras,
            &[0],
            "algo.exe".into(),
            999_999
        ));
        // PID propio dentro del grupo => protegido.
        assert!(instancias_protegidas(
            &muestras,
            &[1],
            "otro.exe".into(),
            500
        ));
        // Grupo normal => terminable.
        assert!(!instancias_protegidas(
            &muestras,
            &[1],
            "otro.exe".into(),
            999_999
        ));
    }

    #[test]
    fn filas_individuales_marcan_protegido_pid_0_4_y_propio() {
        let propio = std::process::id();
        let muestras = vec![
            muestra(0, "idle", 0),
            muestra(4, "System", 0),
            muestra(propio, "dstforge.exe", 0),
            muestra(12345, "notepad.exe", 100),
        ];
        let (filas, _) = construir_filas(&muestras, &HashMap::new(), false, propio);
        let por_pid: HashMap<u32, &ProcesoJson> = filas.iter().map(|f| (f.pid, f)).collect();
        assert!(por_pid[&0].protegido);
        assert!(por_pid[&4].protegido);
        assert!(por_pid[&propio].protegido);
        assert!(!por_pid[&12345].protegido);
        assert!(por_pid[&12345].terminable);
    }

    #[test]
    fn terminar_rechaza_sin_pid_ni_nombre() {
        let err = terminar_proceso(None, None).unwrap_err();
        assert_eq!(err.0, 400);
        assert!(!err.1);
    }

    #[test]
    fn terminar_rechaza_pids_0_4_y_propio() {
        for pid in [0i64, 1, 4] {
            let err = terminar_proceso(Some(pid), None).unwrap_err();
            assert_eq!(err.0, 403, "pid {pid}");
            assert!(err.1, "pid {pid} marcado como protegido");
        }
        let propio = std::process::id() as i64;
        let err = terminar_proceso(Some(propio), None).unwrap_err();
        assert_eq!(err.0, 403);
        assert!(err.1);
    }

    #[test]
    fn terminar_rechaza_nombres_protegidos_e_inyeccion() {
        // Nombre del catálogo protegido (case-insensitive).
        let err = terminar_proceso(None, Some("SVCHOST.EXE")).unwrap_err();
        assert_eq!(err.0, 403);
        assert!(err.1);
        // Metacaracteres de shell => 400 sin protegido.
        for nombre in ["a/b", "a;b", "a|b", "a`b", "a b\"c", "../x"] {
            let err = terminar_proceso(None, Some(nombre)).unwrap_err();
            assert_eq!(err.0, 400, "nombre {nombre}");
            assert!(!err.1);
        }
    }

    #[test]
    fn nombres_de_servicio_solo_alphanumeric_guion_y_punto() {
        for bueno in ["Spooler", "wuauserv", "a_b-c.d", "WSearch"] {
            assert!(nombre_servicio_valido(bueno), "{bueno}");
        }
        for malo in [
            "", "a b", "a;b", "a|b", "a&b", "a$b", "a`b", "a\"b", "a\tb", "aéb",
        ] {
            assert!(!nombre_servicio_valido(malo), "debe rechazar {malo:?}");
        }
    }

    #[test]
    fn reiniciar_servicio_valida_nombre_antes_que_catalogo() {
        // Nombre inválido => 400 (aunque el catálogo no lo contenga).
        let err = reiniciar_servicio("Spooler; calc", false).unwrap_err();
        assert_eq!(err.0, 400);
        // Nombre del catálogo pero sin admin => 403 (no llega a PowerShell).
        let err = reiniciar_servicio("Spooler", false).unwrap_err();
        assert_eq!(err.0, 403);
        // Servicio no reiniciable (Dnscache) => 403 con nota.
        let err = reiniciar_servicio("Dnscache", true).unwrap_err();
        assert_eq!(err.0, 403);
        assert!(err.1.contains("protege"));
        // Nombre fuera del catálogo => 400.
        let err = reiniciar_servicio("ServicioInexistente", true).unwrap_err();
        assert_eq!(err.0, 400);
    }

    #[test]
    fn estados_de_servicio_se_mapean_como_en_python() {
        assert_eq!(estado_servicio_raw("4"), "Running");
        assert_eq!(estado_servicio_raw("1"), "Stopped");
        assert_eq!(estado_servicio_raw("Running"), "Running");
        assert_eq!(estado_es("Running"), "En ejecución");
        assert_eq!(estado_es("Stopped"), "Detenido");
        assert_eq!(estado_es("Rarito"), "Rarito");
        assert_eq!(estado_es(""), "Desconocido");
        assert_eq!(tipo_inicio_raw("2"), "Automatic");
        assert_eq!(tipo_inicio_raw("Manual"), "Manual");
    }

    #[test]
    fn redondeo_a_un_decimal_coincide_con_python() {
        assert_eq!(redondear_1_decimal(1.25), 1.2); // half-to-even
        assert_eq!(redondear_1_decimal(1.35), 1.4);
        assert_eq!(redondear_1_decimal(2.0), 2.0);
        assert_eq!(redondear_1_decimal(0.04), 0.0);
    }
}
