//! DSTForge v2.0.0 — diagnóstico del sistema (puerto fiel de
//! `core/diagnostico.py` de DSTForge v1.7.0).
//!
//! Funcionalidades:
//!
//! * `obtener_resumen_sistema()`: resumen rápido de la tarjeta «Estado
//!   rápido del sistema» — RAM (GlobalMemoryStatusEx), uptime
//!   (GetTickCount64, «2d 5h 14m»), edición/version/build de Windows con
//!   normalización «Windows 10 ...» -> «Windows 11 ...» (build >= 22000),
//!   pagefile.sys, batería (GetSystemPowerStatus + plan «Ahorro de
//!   energía»), hardware cacheado del Registro (CPU/GPU/modelo), carga de
//!   CPU (GetSystemTimes, dos muestras a 0.4 s) y recuento de procesos
//!   (CreateToolhelp32Snapshot).
//! * `obtener_eventos_criticos(limite)`: últimos eventos críticos
//!   (41/1001/4101/6008) vía una sola llamada a PowerShell con
//!   Get-WinEvent + ConvertTo-Json -Compress; fechas normalizadas
//!   («/Date(ms)/» -> hora local, ISO recortado a segundos), mensajes
//!   limpiados de marcas invisibles y colapsados, truncados a 240
//!   caracteres; JAMÁS falla (devuelve `[]`).
//! * Handlers `api_diagnostico` (`GET /api/sistema/diagnostico`) y
//!   `api_elevar` (`POST /api/sistema/elevar`, CSRF + UAC).
//!
//! El contrato JSON es idéntico byte a byte a lo que consume
//! `static/app.js` de AAL. Todo el FFI es directo (kernel32 + advapi32),
//! igual que el patrón de instancias PRIVADAS de kernel32 del Python:
//! los prototipos de este módulo son aislados de los de `procesos.rs`.

use std::ffi::c_void;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};

use crate::api_common;
use crate::config;

// ---------------------------------------------------------------------------
// Estructuras Win32 (Toolhelp32 / power / SYSTEMTIME) — replican los ctypes
// de core/diagnostico.py (instancia privada de kernel32, como en Python)
// ---------------------------------------------------------------------------

#[repr(C)]
struct ProcessEntry32W {
    dw_size: u32,
    cnt_usage: u32,
    th32_process_id: u32,
    th32_default_heap_id: usize, // c_void_p (ULONG_PTR)
    th32_module_id: u32,
    cnt_threads: u32,
    th32_parent_process_id: u32,
    pc_pri_class_base: i32,
    dw_flags: u32,
    sz_exe_file: [u16; 260], // MAX_PATH
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct FileTime {
    dw_low_date_time: u32,
    dw_high_date_time: u32,
}

/// SYSTEMTIME de FileTimeToSystemTime (para «/Date(ms)/» -> hora local).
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

/// Bandera de snapshot para procesos (TH32CS_SNAPPROCESS) y «handle
/// inválido» en 64 bits, como `_TH32CS_SNAPPROCESS`/`_INVALID_HANDLE_VALUE`.
const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
const INVALID_HANDLE_VALUE: usize = usize::MAX;

#[link(name = "kernel32")]
extern "system" {
    fn GetTickCount64() -> u64;
    fn GetSystemTimes(
        idle: *mut FileTime,
        kernel: *mut FileTime,
        user: *mut FileTime,
    ) -> i32;
    fn FileTimeToSystemTime(
        file_time: *const FileTime,
        system_time: *mut SystemTimeWin,
    ) -> i32;
    fn CreateToolhelp32Snapshot(flags: u32, process_id: u32) -> *mut c_void;
    fn Process32FirstW(snapshot: *mut c_void, entry: *mut ProcessEntry32W) -> i32;
    fn Process32NextW(snapshot: *mut c_void, entry: *mut ProcessEntry32W) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

// ---------------------------------------------------------------------------
// Registro (advapi32 puro): lectura de solo lectura de valores REG_SZ
// ---------------------------------------------------------------------------

type HKEY = *mut c_void;

/// HKEY_LOCAL_MACHINE con la extensión de signo a 64 bits del macro C
/// `((HKEY)0x80000002)`.
const HKEY_LOCAL_MACHINE: HKEY = (-2147483646i64) as HKEY;
const KEY_READ: u32 = 0x20019;

#[link(name = "advapi32")]
extern "system" {
    fn RegOpenKeyExW(
        clave: HKEY,
        subclave: *const u16,
        reservado: u32,
        acceso: u32,
        resultado: *mut HKEY,
    ) -> i32;
    fn RegQueryValueExW(
        clave: HKEY,
        nombre: *const u16,
        reservado: *mut u32,
        tipo: *mut u32,
        datos: *mut u8,
        tamano: *mut u32,
    ) -> i32;
    fn RegEnumKeyExW(
        clave: HKEY,
        indice: u32,
        nombre: *mut u16,
        tamano_nombre: *mut u32,
        clase: *mut c_void,
        tamano_clase: *mut u32,
        datos: *mut u8,
        tamano_datos: *mut u32,
    ) -> i32;
    fn RegCloseKey(clave: HKEY) -> i32;
}

/// Cadena UTF-16 con terminador NUL (como `ctypes.create_unicode_buffer`).
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Abre una subclave HIJO en solo lectura (IMP-08): `RegQueryValueExW` solo
/// acepta un handle de clave o una subruta relativa a una clave ya abierta,
/// y la ruta «0001\DriverDesc» no se resuelve contra el manejador padre en
/// todos los casos; se abre la subclave y se consulta sobre su handle.
fn abrir_subclave(padre: HKEY, subclave: &str) -> Option<HKEY> {
    let ruta = wide(subclave);
    let mut clave: HKEY = std::ptr::null_mut();
    let rc = unsafe { RegOpenKeyExW(padre, ruta.as_ptr(), 0, KEY_READ, &mut clave) };
    if rc == 0 {
        Some(clave)
    } else {
        None
    }
}

/// Abre una subclave de HKLM en solo lectura; `None` ante cualquier fallo.
fn abrir_hklm(subclave: &str) -> Option<HKEY> {
    let ruta = wide(subclave);
    let mut clave: HKEY = std::ptr::null_mut();
    let rc = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            ruta.as_ptr(),
            0,
            KEY_READ,
            &mut clave,
        )
    };
    if rc == 0 {
        Some(clave)
    } else {
        None
    }
}

/// Decodifica un REG_SZ (UTF-16) hasta el primer NUL; descarta bytes sueltos.
fn decodedes_sz(bytes: &[u8]) -> String {
    let mut unidades: Vec<u16> = Vec::new();
    let mut iter = bytes.chunks_exact(2);
    for chunk in &mut iter {
        let u = u16::from_le_bytes([chunk[0], chunk[1]]);
        if u == 0 {
            break;
        }
        unidades.push(u);
    }
    String::from_utf16_lossy(&unidades)
}

/// Lee un valor REG_SZ del Registro (solo lectura); `None` ante cualquier
/// fallo (equivale al `OSError` de `winreg.QueryValueEx`).
fn leer_valor_sz(clave: HKEY, nombre: &str) -> Option<String> {
    let valor_wide = wide(nombre);
    let mut tipo = 0u32;
    let mut tamano = 0u32;
    // Primera pasada: consulta del tamaño requerido (búfer nulo).
    let rc = unsafe {
        RegQueryValueExW(
            clave,
            valor_wide.as_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut tamano,
        )
    };
    if rc != 0 {
        return None;
    }
    // Segunda pasada: lectura con búfer crecido si hace falta (REG_SZ grande).
    let mut buffer = vec![0u8; tamano as usize];
    let rc = unsafe {
        RegQueryValueExW(
            clave,
            valor_wide.as_ptr(),
            std::ptr::null_mut(),
            &mut tipo,
            buffer.as_mut_ptr(),
            &mut tamano,
        )
    };
    if rc != 0 {
        return None;
    }
    Some(decodedes_sz(&buffer[..tamano as usize]))
}

/// `_leer_valor_registro`: lectura directa de HKLM\subclave\nombre; «» ante
/// cualquier fallo (nunca lanza).
fn leer_valor_registro(subclave: &str, nombre: &str) -> String {
    let Some(clave) = abrir_hklm(subclave) else {
        return String::new();
    };
    let valor = leer_valor_sz(clave, nombre).unwrap_or_default();
    unsafe {
        RegCloseKey(clave);
    }
    valor.trim().to_string()
}

// ---------------------------------------------------------------------------
// RAM / uptime / carga de CPU / recuento de procesos
// ---------------------------------------------------------------------------

/// Milisegundos desde el arranque (GetTickCount64, no se desborda a los
/// 49.7 días). Python devuelve None si kernel32 no está disponible; en Rust
/// la llamada siempre existe, así que se devuelve siempre el valor.
fn leer_uptime_ms() -> Option<u64> {
    Some(unsafe { GetTickCount64() })
}

/// Formatea milisegundos como «2d 5h 14m» (omite las unidades en cero; los
/// ceros se muestran como «0m»). `None` produce «—».
fn formatear_uptime(ms: Option<u64>) -> String {
    let Some(ms) = ms else {
        return "—".to_string();
    };
    let total_min = ms / 60_000;
    let dias = total_min / 1440;
    let resto_min = total_min % 1440;
    let horas = resto_min / 60;
    let minutos = resto_min % 60;
    let mut partes: Vec<String> = Vec::new();
    if dias > 0 {
        partes.push(format!("{dias}d"));
    }
    if horas > 0 {
        partes.push(format!("{horas}h"));
    }
    partes.push(format!("{minutos}m"));
    partes.join(" ")
}

/// (idle, kernel+user) en ticks de 100 ns vía GetSystemTimes, o None. El
/// tiempo de kernel INCLUYE el idle: la carga real es 1 - idle/(kernel+user).
fn muestra_cpu() -> Option<(u64, u64)> {
    let mut idle = FileTime::default();
    let mut kernel = FileTime::default();
    let mut user = FileTime::default();
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return None;
    }
    let ticks = |ft: FileTime| ((ft.dw_high_date_time as u64) << 32)
        | (ft.dw_low_date_time as u64);
    Some((ticks(idle), ticks(kernel) + ticks(user)))
}

/// % de carga de la CPU (0-100) muestreando GetSystemTimes dos veces con
/// 0.4 s entre medias; None si cualquier llamada falla. Python usa
/// `int(round(...))` (banker's rounding); aquí se replica con
/// `format!("{:.0}")` (igual que CPython `round` en este rango).
fn leer_carga_cpu() -> Option<i64> {
    let a = muestra_cpu()?;
    std::thread::sleep(Duration::from_millis(400));
    let b = muestra_cpu()?;
    let d_idle = b.0.saturating_sub(a.0);
    let d_total = b.1.saturating_sub(a.1).max(1);
    let pct = 100.0_f64 * (1.0 - (d_idle as f64) / (d_total as f64));
    let redondeado: i64 = format!("{pct:.0}").parse().unwrap_or(0);
    Some(redondeado.clamp(0, 100))
}

/// Número de procesos activos (CreateToolhelp32Snapshot) o None si el
/// snapshot falla.
fn contar_procesos() -> Option<u64> {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot.is_null() || snapshot as usize == INVALID_HANDLE_VALUE {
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
        let mut total: u64 = 0;
        if Process32FirstW(snapshot, &mut entrada) != 0 {
            total += 1;
            while Process32NextW(snapshot, &mut entrada) != 0 {
                total += 1;
            }
        }
        CloseHandle(snapshot);
        Some(total)
    }
}

// ---------------------------------------------------------------------------
// Información de versión de Windows (Registro)
// ---------------------------------------------------------------------------

/// Subclave del Registro con la información de versión de Windows.
const CLAVE_VERSION_NT: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

/// (edición, versión comercial, build) desde el Registro (nunca lanza):
/// ProductName, DisplayVersion y CurrentBuild con su UBR («22631.4317»).
fn leer_info_so() -> (String, String, String) {
    let Some(clave) = abrir_hklm(CLAVE_VERSION_NT) else {
        return (String::new(), String::new(), String::new());
    };
    let edition = leer_valor_sz(clave, "ProductName")
        .unwrap_or_default()
        .trim()
        .to_string();
    let version = leer_valor_sz(clave, "DisplayVersion")
        .unwrap_or_default()
        .trim()
        .to_string();
    let build_raw = leer_valor_sz(clave, "CurrentBuild")
        .unwrap_or_default()
        .trim()
        .to_string();
    let ubr = leer_valor_sz(clave, "UBR")
        .unwrap_or_default()
        .trim()
        .to_string();
    unsafe {
        RegCloseKey(clave);
    }
    // CurrentBuild puede ser REG_SZ o REG_DWORD; si la lectura SZ falla se
    // reintenta como DWORD (UBR casi siempre es DWORD).
    let mut build = build_raw;
    if build.is_empty() {
        if let Some(clave2) = abrir_hklm(CLAVE_VERSION_NT) {
            if let Some(dword) = leer_valor_dword(clave2, "CurrentBuild") {
                build = dword.to_string();
            }
            unsafe {
                RegCloseKey(clave2);
            }
        }
    }
    let mut ubr_num: Option<u32> = ubr.parse().ok();
    if ubr_num.is_none() {
        if let Some(clave2) = abrir_hklm(CLAVE_VERSION_NT) {
            ubr_num = leer_valor_dword(clave2, "UBR");
            unsafe {
                RegCloseKey(clave2);
            }
        }
    }
    let mut build = build;
    if let Some(u) = ubr_num {
        if u > 0 {
            build = format!("{build}.{u}");
        }
    }
    (edition, version, build)
}

/// Lee un REG_DWORD; None si no existe o no es DWORD (tipo != 4).
fn leer_valor_dword(clave: HKEY, nombre: &str) -> Option<u32> {
    let valor_wide = wide(nombre);
    let mut tipo = 0u32;
    let mut tamano = 4u32;
    let mut dato = 0u32;
    let rc = unsafe {
        RegQueryValueExW(
            clave,
            valor_wide.as_ptr(),
            std::ptr::null_mut(),
            &mut tipo,
            &mut dato as *mut u32 as *mut u8,
            &mut tamano,
        )
    };
    if rc != 0 || tipo != 4 {
        return None;
    }
    Some(dato)
}

/// Tamaño de pagefile.sys en bytes, o None si no se puede leer (el
/// contenido NO se toca; sin privilegios puede estar bloqueado).
fn tamano_pagefile() -> Option<u64> {
    let unidad = std::env::var("SystemDrive")
        .unwrap_or_else(|_| "C:".to_string());
    let unidad = unidad.trim_end_matches('\\');
    let ruta = format!("{unidad}\\pagefile.sys");
    std::fs::metadata(ruta).ok().map(|m| m.len())
}

/// Normaliza «Windows 10 ...» a «Windows 11 ...» si el build (parte ENTERA
/// antes del punto; el UBR no cuenta) es >= 22000.
fn normalizar_edicion_win11(edicion: &str, build: &str) -> String {
    let texto = edicion.trim();
    if !texto.starts_with("Windows 10") {
        return texto.to_string();
    }
    let base = build.trim().split('.').next().unwrap_or("");
    let compilacion: i64 = match base.parse() {
        Ok(v) => v,
        Err(_) => return texto.to_string(),
    };
    if compilacion < 22000 {
        return texto.to_string();
    }
    format!("Windows 11{}", &texto["Windows 10".len()..])
}

// ---------------------------------------------------------------------------
// Batería (GetSystemPowerStatus) y plan «Ahorro de energía»
// ---------------------------------------------------------------------------

/// Constantes de BatteryFlag / ACLineStatus / BatteryLifePercent (winnt.h).
// IMP-08: ACLineStatus 1 = «en línea» (alimentación AC). Con 0 («funcionando
// con batería») la carga nunca se detectaba. BATERIA_CARGANDO es el flag
// documentado de MSDN para SYSTEM_POWER_STATUS.BatteryFlag: 8 (0x08), no 0x20.
const AC_LINEA: u8 = 1; // ACLineStatus: alimentación AC (en línea)
const BATERIA_CARGANDO: u8 = 0x08; // BatteryFlag: carga en curso
const BATERIA_SIN_BATERIA: u8 = 0x80; // BatteryFlag: escritorio sin batería
const PERCENTAGE_UNKNOWN: u8 = 0xFF; // BatteryLifePercent: desconocido

/// Normalización PURA del estado de `GetSystemPowerStatus`:
/// (BatteryFlag, BatteryLifePercent, ACLineStatus) -> {presente, porcentaje,
/// cargando}. Escritorio (flag 128, `BATERIA_SIN_BATERIA`) => presente:false
/// y porcentaje:null; porcentaje 255 (`PERCENTAGE_UNKNOWN`) => null;
/// «cargando» solo con ACLineStatus=AC (`AC_LINEA`, valor 1) Y el flag de
/// carga en curso (`BATERIA_CARGANDO`, 0x08). Sin
/// FFI ni Registro: testeable directamente (el plan «Ahorro de energía» se
/// añade aparte en `leer_bateria`).
fn normalizar_bateria(bandera: u8, percent: u8, ac: u8) -> Value {
    let presente = bandera & BATERIA_SIN_BATERIA == 0;
    if !presente {
        return json!({
            "presente": false,
            "porcentaje": null,
            "cargando": false,
        });
    }
    let porcentaje = if percent >= PERCENTAGE_UNKNOWN {
        Value::Null
    } else {
        json!(percent.min(100))
    };
    let cargando = ac == AC_LINEA && bandera & BATERIA_CARGANDO != 0;
    json!({
        "presente": presente,
        "porcentaje": porcentaje,
        "cargando": cargando,
    })
}

// ---------------------------------------------------------------------------
// Salud de batería (v2.2 lote 9): powercfg /batteryreport /xml
// ---------------------------------------------------------------------------

/// v2.2 lote 9: salud de batería extraída del informe XML de
/// `powercfg /batteryreport /xml`. Estructura PURA: cada campo es `None`
/// cuando el informe no aporta ese dato (testeable sin hardware ni powercfg).
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub(crate) struct SaludBateria {
    pub capacidad_diseno_mwh: Option<u64>,
    pub capacidad_actual_mwh: Option<u64>,
    pub salud_pct: Option<u64>,
    pub ciclos: Option<u64>,
}

/// Extrae un número de una etiqueta del informe XML de batería. Acepta el
/// formato de Windows `<DESIGN CAPACITY mWh="68475">` (valor en el atributo
/// `mWh`) y la forma camelCase `<DesignCapacity>68475</DesignCapacity>`
/// (valor como texto), sin distinguirse de mayúsculas. `None` si la etiqueta
/// no existe o su valor no es numérico (`-`, vacío…). PURA: sin FFI ni disco.
fn valor_bateria_xml(xml: &str, etiqueta: &str) -> Option<u64> {
    // Objetivo normalizado: sin espacios y en minúsculas («designcapacity»).
    let objetivo: String = etiqueta
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_lowercase();
    let bajo = xml.to_lowercase();
    let bytes: Vec<char> = bajo.chars().collect();
    let mut pos = 0usize;
    while let Some(rel) = bytes[pos..].iter().position(|&c| c == '<') {
        let i = pos + rel;
        let Some(fin) = bytes[i..].iter().position(|&c| c == '>') else {
            break; // '<' sin '>': basura, se corta
        };
        // Contenido de la etiqueta de apertura (sin '>' ni la '/').
        let tag: String = bytes[i..i + fin].iter().collect();
        let es_cierre = tag.starts_with("</");
        // Nombre normalizado: se corta en el primer '=' (fin del nombre,
        // antes de los atributos) y se descartan '<', '/' y espacios:
        // «<design capacity mwh» -> «designcapacity». Las etiquetas de
        // Windows llevan espacios internos («DESIGN CAPACITY»).
        let corte = tag.find('=').unwrap_or(tag.len());
        let nombre: String = tag[..corte]
            .chars()
            .filter(|c| *c != '<' && *c != '/' && !c.is_whitespace())
            .collect();
        if !es_cierre
            && nombre.len() >= objetivo.len()
            && nombre.starts_with(&objetivo)
        {
            // a) Atributo mWh="NNN" (formato real de Windows). La aguja
            // «mwh="» mide 5 caracteres.
            if let Some(p) = tag.find("mwh=\"") {
                let despues = &tag[p + 5..];
                if let Some(cierre) = despues.find('"') {
                    if let Some(n) = solo_digitos(&despues[..cierre]) {
                        return Some(n);
                    }
                }
            }
            // b) Texto entre '>' y el siguiente '<' (forma camelCase).
            let texto_ini = i + fin + 1;
            let texto_fin = bytes[texto_ini..]
                .iter()
                .position(|&c| c == '<')
                .map(|p| texto_ini + p)
                .unwrap_or(bytes.len());
            let texto: String = bytes[texto_ini..texto_fin].iter().collect();
            if let Some(n) = solo_digitos(&texto) {
                return Some(n);
            }
        }
        pos = i + fin + 1;
    }
    None
}

/// Solo dígitos ASCII convertidos a u64; `None` si el texto no contiene
/// ningún dígito (p. ej. «-» o vacío en el informe).
fn solo_digitos(texto: &str) -> Option<u64> {
    let digitos: String = texto.chars().filter(|c| c.is_ascii_digit()).collect();
    if digitos.is_empty() {
        return None;
    }
    digitos.parse().ok()
}

/// Parseador PURO del XML de `powercfg /batteryreport /xml`: extrae la
/// capacidad de diseño, la capacidad de carga completa y los ciclos de la
/// PRIMERA batería instalada. `salud_pct` = redondo(actual*100/diseño) solo
/// cuando existen ambas capacidades y el diseño es > 0. Nunca lanza.
fn parsear_bateria_xml(xml: &str) -> SaludBateria {
    let diseno = valor_bateria_xml(xml, "DesignCapacity");
    let actual = valor_bateria_xml(xml, "FullChargeCapacity");
    let ciclos = valor_bateria_xml(xml, "CycleCount");
    let salud_pct = match (diseno, actual) {
        (Some(d), Some(a)) if d > 0 => Some(((a.saturating_mul(100)) + d / 2) / d),
        _ => None,
    };
    SaludBateria {
        capacidad_diseno_mwh: diseno,
        capacidad_actual_mwh: actual,
        salud_pct,
        ciclos,
    }
}

/// Genera el informe temporal con `powercfg /batteryreport /xml /output`
/// (timeout 10 s vía `ejecutar_con_sondeo`) y lo parsea; el XML temporal se
/// BORRA siempre. Solo se llama con batería presente (escritorio: 0 ms, sin
/// powercfg). Nunca lanza: ante cualquier fallo, `SaludBateria::default()`.
fn salud_bateria_powercfg() -> SaludBateria {
    let ruta = std::env::temp_dir().join(format!("dstforge_batteryreport_{}.xml", std::process::id()));
    let mut cmd = std::process::Command::new("powercfg.exe");
    cmd.arg("/batteryreport").arg("/xml").arg("/output").arg(&ruta);
    let salida = api_common::ejecutar_con_sondeo(&mut cmd, Duration::from_secs(10), None);
    if salida.fallo.is_some() || salida.agotado {
        let _ = std::fs::remove_file(&ruta);
        return SaludBateria::default();
    }
    let texto = std::fs::read_to_string(&ruta).unwrap_or_default();
    let _ = std::fs::remove_file(&ruta); // el XML temporal se borra SIEMPRE
    parsear_bateria_xml(&texto)
}

/// Estado de la batería: {presente, porcentaje, cargando, ahorro_energia} y
/// (v2.2 lote 9) capacidad_diseno_mwh / capacidad_actual_mwh / salud_pct /
/// ciclos — estos últimos solo con batería presente. Escritorio =>
/// {presente:false, porcentaje:null, cargando:false, ahorro_energia:false} y
/// las cuatro claves de salud en null (sin powercfg: 0 ms); laptop =>
/// porcentaje 0..100 (null si el SO informa 255/desconocido). Nunca lanza:
/// cualquier fallo se traduce a «sin batería».
fn leer_bateria() -> Value {
    // Bindings oficiales del crate `windows` (feature Win32_System_Power):
    // la estructura y la firma son las de MSDN, sin FFI manual.
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut estado = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut estado) }.is_err() {
        return json!({
            "presente": false,
            "porcentaje": null,
            "cargando": false,
            "ahorro_energia": false,
        });
    }
    let mut valor = normalizar_bateria(
        estado.BatteryFlag,
        estado.BatteryLifePercent,
        estado.ACLineStatus,
    );
    // El plan «Ahorro de energía» del Registro solo se consulta con batería.
    let presente = valor.get("presente").and_then(Value::as_bool).unwrap_or(false);
    valor["ahorro_energia"] = json!(presente && ahorro_energia_activo());
    // v2.2 lote 9: salud de batería vía powercfg SOLO con batería presente
    // (en un escritorio no se ejecuta powercfg: coste 0 ms, claves en null).
    let salud = if presente {
        salud_bateria_powercfg()
    } else {
        SaludBateria::default()
    };
    valor["capacidad_diseno_mwh"] = json!(salud.capacidad_diseno_mwh);
    valor["capacidad_actual_mwh"] = json!(salud.capacidad_actual_mwh);
    valor["salud_pct"] = json!(salud.salud_pct);
    valor["ciclos"] = json!(salud.ciclos);
    valor
}

/// GUID del plan de energía «Ahorro de energía» (Power saver) de Windows
/// (IMP-08: el GUID estándar es este; el anterior no coincidía con ningún
/// plan real, así que `ahorro_energia` siempre salía false).
const GUID_PLAN_AHORRO: &str = "a1841308-3541-4fab-bc81-f71556f20b4a";

/// Subclaves de solo lectura del Registro para el resumen de hardware.
const CLAVE_POWER_SCHEMES: &str =
    r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes";
const CLAVE_CPU: &str = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";
const CLAVE_MODELO_EQUIPO: &str = r"HARDWARE\DESCRIPTION\System";
const CLAVE_VIDEO: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";

/// True si el plan de energía activo es «Ahorro de energía» (Registro);
/// ante cualquier fallo False (nunca lanza).
fn ahorro_energia_activo() -> bool {
    let Some(clave) = abrir_hklm(CLAVE_POWER_SCHEMES) else {
        return false;
    };
    let valor = leer_valor_sz(clave, "ActivePowerScheme");
    unsafe {
        RegCloseKey(clave);
    }
    valor
        .map(|v| v.trim().to_lowercase() == GUID_PLAN_AHORRO)
        .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Resumen de hardware cacheado (CPU / GPU / modelo de equipo)
// ---------------------------------------------------------------------------

/// Modelo de la CPU vía Registro; «» ante cualquier fallo.
fn leer_cpu() -> String {
    leer_valor_registro(CLAVE_CPU, "ProcessorNameString")
}

/// Modelo/fabricante del equipo: SystemProductName si existe; si no,
/// Manufacturer + Version combinados («LENOVO 82KU»).
fn leer_modelo_equipo() -> String {
    let modelo = leer_valor_registro(CLAVE_MODELO_EQUIPO, "SystemProductName");
    if !modelo.is_empty() {
        return modelo;
    }
    let fabricante = leer_valor_registro(CLAVE_MODELO_EQUIPO, "Manufacturer");
    let version = leer_valor_registro(CLAVE_MODELO_EQUIPO, "Version");
    let mut partes: Vec<&str> = Vec::new();
    if !fabricante.is_empty() {
        partes.push(&fabricante);
    }
    if !version.is_empty() {
        partes.push(&version);
    }
    partes.join(" ")
}

/// Nombres de las GPU instaladas enumerando los subclaves de video
/// (000N..): DriverDesc de cada adaptador, sin duplicados y en orden de
/// aparición.
fn leer_gpus() -> Vec<String> {
    let Some(base) = abrir_hklm(CLAVE_VIDEO) else {
        return Vec::new();
    };
    let mut nombres: Vec<String> = Vec::new();
    let mut indice = 0u32;
    loop {
        let mut nombre_buf = [0u16; 256];
        let mut tamano = 256u32;
        let rc = unsafe {
            RegEnumKeyExW(
                base,
                indice,
                nombre_buf.as_mut_ptr(),
                &mut tamano,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if rc != 0 {
            break;
        }
        indice += 1;
        let fin = nombre_buf
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(nombre_buf.len());
        let sub = String::from_utf16_lossy(&nombre_buf[..fin]);
        if !sub.chars().all(|c| c.is_ascii_digit()) || sub.is_empty() {
            continue;
        }
        // IMP-08: se abre la subclave del adaptador («0001»), se consulta
        // «DriverDesc» sobre ese handle hijo y se cierra.
        let desc = abrir_subclave(base, &sub)
            .and_then(|hijo| {
                let valor = leer_valor_sz(hijo, "DriverDesc");
                unsafe {
                    RegCloseKey(hijo);
                }
                valor
            })
            .map(|v| v.trim().to_string())
            .unwrap_or_default();
        if !desc.is_empty() && !nombres.contains(&desc) {
            nombres.push(desc);
        }
    }
    unsafe {
        RegCloseKey(base);
    }
    nombres
}

/// Caché del resumen de hardware: se rellena tras la primera lectura
/// exitosa y las llamadas posteriores devuelven una COPIA sin tocar el
/// Registro. El lock protege lectura/escritura entre hilos.
struct HardwareCache {
    cpu: String,
    gpu: Vec<String>,
    modelo_equipo: String,
}

impl Default for HardwareCache {
    fn default() -> Self {
        Self {
            cpu: String::new(),
            gpu: Vec::new(),
            modelo_equipo: String::new(),
        }
    }
}

impl HardwareCache {
    fn alguno_util(&self) -> bool {
        !self.cpu.is_empty() || !self.gpu.is_empty() || !self.modelo_equipo.is_empty()
    }
    fn a_json(&self) -> Value {
        json!({
            "cpu": self.cpu,
            "gpu": self.gpu,
            "modelo_equipo": self.modelo_equipo,
        })
    }
}

static HW_CACHE: Mutex<Option<HardwareCache>> = Mutex::new(None);

/// {cpu, gpu, modelo_equipo} cacheado tras la primera lectura (nunca lanza):
/// si algo útil se pudo leer se fija la caché (para no fijar una caché vacía
/// por un fallo transitorio); si no, se reintenta en la siguiente llamada.
fn obtener_hardware() -> Value {
    if let Ok(guard) = HW_CACHE.lock() {
        if let Some(cache) = guard.as_ref() {
            if cache.alguno_util() {
                return cache.a_json();
            }
        }
    }
    let mut hardware = HardwareCache::default();
    hardware.cpu = leer_cpu();
    hardware.gpu = leer_gpus();
    hardware.modelo_equipo = leer_modelo_equipo();
    if hardware.alguno_util() {
        if let Ok(mut guard) = HW_CACHE.lock() {
            *guard = Some(hardware.clone_fields());
        }
    }
    hardware.a_json()
}

impl HardwareCache {
    fn clone_fields(&self) -> HardwareCache {
        HardwareCache {
            cpu: self.cpu.clone(),
            gpu: self.gpu.clone(),
            modelo_equipo: self.modelo_equipo.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// Resumen rápido del sistema
// ---------------------------------------------------------------------------

/// Resumen rápido para la tarjeta «Estado rápido del sistema» (nunca lanza).
/// Claves del contrato JSON que consume static/app.js: ram_total / ram_usada
/// / ram_libre (bytes) y ram_pct; uptime («2d 5h 14m» o «—»); so_edicion /
/// so_version / so_build; pagefile_bytes (o null); bateria
/// {presente, porcentaje, cargando, ahorro_energia} + (v2.2 lote 9, solo con
/// batería) capacidad_diseno_mwh / capacidad_actual_mwh / salud_pct / ciclos;
/// hardware {cpu, gpu, modelo_equipo} (cacheado); cpu {nucleos, pct} (o null);
/// procesos (recuento o null).
pub fn obtener_resumen_sistema() -> Value {
    let (total, disponible, pct) = crate::procesos::memoria_sistema();
    let usada = total.saturating_sub(disponible);
    let (edicion, version, build) = leer_info_so();
    let nucleos = std::thread::available_parallelism()
        .map(|n| n.get() as i64)
        .unwrap_or(0);
    json!({
        "ram_total": total,
        "ram_usada": usada,
        "ram_libre": disponible,
        "ram_pct": pct,
        "uptime": formatear_uptime(leer_uptime_ms()),
        "so_edicion": normalizar_edicion_win11(&edicion, &build),
        "so_version": version,
        "so_build": build,
        "pagefile_bytes": tamano_pagefile(),
        "bateria": leer_bateria(),
        "hardware": obtener_hardware(),
        "cpu": {"nucleos": nucleos, "pct": leer_carga_cpu()},
        "procesos": contar_procesos(),
    })
}

// ---------------------------------------------------------------------------
// Visor de errores críticos (BSOD / TDR / Kernel-Power)
// ---------------------------------------------------------------------------

/// Longitud máxima del Message que se conserva (se trunca con «…»): los
/// mensajes de BugCheck/WER pueden medir miles de caracteres.
const LIMITE_MENSAJE: usize = 240;

/// Categoría/severidad/explicación para la UI de cada id de Get-WinEvent.
fn info_evento(id: i64) -> (&'static str, &'static str, &'static str) {
    match id {
        41 => (
            "Kernel-Power",
            "crítica",
            "El equipo se reinició de forma inesperada: corte de energía, \
             apagado forzado o pánico sin volcado.",
        ),
        1001 => (
            "Error crítico del sistema",
            "crítica",
            "Fallo crítico registrado (BSOD/BugCheck o informe de error de \
             Windows).",
        ),
        4101 => (
            "Reinicio del driver de pantalla (TDR)",
            "advertencia",
            "El driver de pantalla dejó de responder y Windows lo reinició \
             (TDR): la pantalla parpadeó o se congeló un instante.",
        ),
        6008 => (
            "Apagado inesperado",
            "crítica",
            "El registro de eventos indica que el sistema se apagó de forma \
             inesperada.",
        ),
        _ => (
            "", // reserva: se resuelve con el ProviderName en mapear_evento
            "crítica",
            "Evento crítico registrado en el visor de eventos.",
        ),
    }
}

/// Caracteres invisibles que ensucian los Message de Get-WinEvent: marcas
/// direccionales/bidi (categoría Unicode Cf) y los caracteres de control C0/C1
/// (Cc), salvo tabulador y saltos de línea (que `split` colapsa al normalizar).
fn limpiar_marcas_invisibles(texto: &str) -> String {
    texto
        .chars()
        .filter(|&ch| {
            if matches!(ch, '\t' | '\n' | '\r') {
                return true; // se conservan: str.split() ya los colapsa
            }
            !es_control_o_formato(ch)
        })
        .collect()
}

/// True si `ch` es de categoría Cc (control C0/C1) o Cf (formato): los dos
/// grupos que descarta `unicodedata.category(ch) in ("Cc", "Cf")`.
fn es_control_o_formato(ch: char) -> bool {
    let c = ch as u32;
    if c <= 0x1F || (0x7F..=0x9F).contains(&c) {
        return true; // Cc: controles C0 y C1
    }
    es_formato(ch) // Cf: marcas direccionales y caracteres de formato
}

/// Caracteres de formato (Cf): marcas direccionales/bidi, ZWSP/ZWNJ/ZWJ,
/// LRE/RLE/PDF/LRI/RLI/FSI, etc. — los que ensucian los Message.
fn es_formato(ch: char) -> bool {
    matches!(
        ch,
        '\u{00AD}'   // SOFT HYPHEN
            | '\u{0600}'..='\u{0605}' // ARABIC NUMBER SIGN..STAR
            | '\u{061C}'  // ARABIC LETTER MARK
            | '\u{070F}'  // SYRIAC ABBREVIATION MARK
            | '\u{180E}'  // MONGOLIAN VOWEL SEPARATOR
            | '\u{200B}'..='\u{200F}' // ZWSP, ZWNJ, ZWJ, LRM, RLM
            | '\u{202A}'..='\u{202E}' // LRE, RLE, PDF, LRO, RLO
            | '\u{2060}'..='\u{2064}' // WORD JOINER..INVISIBLE PLUS
            | '\u{2066}'..='\u{206F}' // LRI, RLI, FSI, PDI..deprecated
            | '\u{FEFF}'  // ZERO WIDTH NO-BREAK SPACE
            | '\u{FFF9}'..='\u{FFFB}' // INTERLINEAR ANNOTATION MARKS
            | '\u{1D173}'..='\u{1D17A}' // musical format controls
            | '\u{E0001}' //LANGUAGE TAG
    )
}

/// Convierte un objeto de Get-WinEvent+ConvertTo-Json al contrato del
/// frontend: {fecha_iso, id, proveedor, categoria, severidad, explicacion,
/// mensaje}. None si el registro no es un evento utilizable.
fn mapear_evento(crudo: &Value) -> Option<Value> {
    let obj = crudo.as_object()?;
    let id_evento = obj.get("Id").and_then(|v| v.as_i64()).or_else(|| {
        // ConvertTo-Json a veces serializa enteros grandes como float.
        obj.get("Id").and_then(|v| v.as_f64()).map(|f| f as i64)
    })?;
    let proveedor = obj
        .get("ProviderName")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let (categoria, severidad, explicacion) = info_evento(id_evento);
    let (categoria, explicacion) = if categoria.is_empty() {
        (
            if proveedor.is_empty() {
                "Evento del sistema"
            } else {
                &proveedor
            },
            explicacion,
        )
    } else {
        (categoria, explicacion)
    };

    // Los mensajes de BugCheck/WER llevan saltos de línea, espacios
    // repetidos y marcas direccionales invisibles: se limpian, se colapsan a
    // una sola línea y se truncan a LIMITE_MENSAJE.
    let mensaje_crudo = obj
        .get("Message")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let mensaje = colapsar_espacios(&limpiar_marcas_invisibles(mensaje_crudo));
    let mensaje = if mensaje.chars().count() > LIMITE_MENSAJE {
        let truncado: String = mensaje.chars().take(LIMITE_MENSAJE - 1).collect();
        format!("{truncado}…")
    } else {
        mensaje
    };

    Some(json!({
        "fecha_iso": parsear_fecha(obj.get("TimeCreated")),
        "id": id_evento,
        "proveedor": proveedor,
        "categoria": categoria,
        "severidad": severidad,
        "explicacion": explicacion,
        "mensaje": mensaje,
    }))
}

/// Colapsa espacios en blanco a un solo espacio y recorta (como
/// `" ".join(texto.split())` de Python).
fn colapsar_espacios(texto: &str) -> String {
    let mut salida = String::with_capacity(texto.len());
    let mut en_espacio = false;
    for ch in texto.chars() {
        if ch.is_whitespace() {
            en_espacio = true;
        } else {
            if en_espacio && !salida.is_empty() {
                salida.push(' ');
            }
            en_espacio = false;
            salida.push(ch);
        }
    }
    salida
}

/// Normaliza TimeCreated a «YYYY-MM-DDTHH:MM:SS» hora local (nunca lanza).
///
/// El formato /Date(ms)/ se convierte con la hora LOCAL del equipo (los ms
/// son epoch UTC reales) vía FILETIME + FileTimeToSystemTime; el ISO se
/// recorta a segundos. Si la forma es desconocida se devuelve la cadena
/// original recortada a 40 caracteres: el frontend puede mostrarla tal cual
/// y el orden estable se conserva.
fn parsear_fecha(valor: Option<&Value>) -> String {
    let s = valor
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if s.is_empty() {
        return String::new();
    }
    // _RE_FECHA_NET = ^/Date\((-?\d+)(?:[+-]\d{4})?\)/$
    if let Some(ms) = parsear_fecha_net(&s) {
        // ms -> epoch UTC -> FILETIME -> hora local.
        if let Some(local) = filetime_epoch_local(ms) {
            return local;
        }
        return recortar_40(&s);
    }
    // _RE_FECHA_ISO = ^(\d{4}-\d{2}-\d{2})[T ](\d{2}:\d{2})(?::(\d{2}))?
    if let Some(iso) = parsear_fecha_iso(&s) {
        return iso;
    }
    recortar_40(&s)
}

/// Recorta a 40 CARACTERES (como `s[:40]` de Python, que corta por
/// codepoint, no por bytes).
fn recortar_40(s: &str) -> String {
    s.chars().take(40).collect()
}

/// Extrae el grupo `(-?\d+)` de `^/Date\((-?\d+)(?:[+-]\d{4})?\)/$`
/// (coincidencia COMPLETA, como `re.match` con `$`).
fn parsear_fecha_net(s: &str) -> Option<i64> {
    let resto = s.strip_prefix("/Date(")?;
    let cierre = resto.find(')')?;
    let cuerpo = &resto[..cierre];
    // Debe quedar exactamente «-?\d+» seguido opcionalmente de ±\d{4}.
    // El corte se hace en el primer '+' o en un '-' NO inicial (el '-' de
    // posición 0 pertenece al número, p. ej. «-42»).
    let corte = cuerpo
        .char_indices()
        .find(|(i, c)| *c == '+' || (*c == '-' && *i > 0))
        .map(|(i, _)| i);
    let (numero, sufijo) = match corte {
        Some(pos) => (&cuerpo[..pos], &cuerpo[pos..]),
        None => (cuerpo, ""),
    };
    let digitos_numero = numero.strip_prefix('-').unwrap_or(numero);
    if digitos_numero.is_empty() || !parsea_solo_digitos(digitos_numero) {
        return None;
    }
    if !sufijo.is_empty() {
        // «[+-]\d{4}» obligatorio en el sufijo.
        let mut chars = sufijo.chars();
        let primero = chars.next()?;
        if primero != '+' && primero != '-' {
            return None;
        }
        let digitos: String = chars.by_ref().take(4).collect();
        if digitos.len() != 4 || !parsea_solo_digitos(&digitos) {
            return None;
        }
        // Nada más después de los 4 dígitos.
        if chars.next().is_some() {
            return None;
        }
    }
    // «/» final obligatorio y nada después.
    if &resto[cierre + 1..] != "/" {
        return None;
    }
    numero.parse().ok()
}

/// True si `s` es no vacío y todos sus chars son dígitos ASCII.
fn parsea_solo_digitos(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

/// Convierte milisegundos de epoch UTC a «YYYY-MM-DDTHH:MM:SS» hora local
/// vía FILETIME + FileTimeToSystemTime; None si la conversión falla o el
/// valor desborda (OverflowError/OSError de Python).
fn filetime_epoch_local(ms: i64) -> Option<String> {
    if ms < 0 {
        return None; // epoch negativo: Python lanza OverflowError/OSError
    }
    // epoch UTC (s) -> 1601-01-01 (epoch FILETIME): + 11644473600 s.
    let epoch_1601 = 11_644_473_600i64;
    let total_seg = ms / 1000;
    let filetime_seg = total_seg.checked_add(epoch_1601)?;
    if filetime_seg < 0 {
        return None;
    }
    // FILETIME cuenta intervalos de 100 ns: segundos * 10_000_000.
    let filetime_100ns = filetime_seg.checked_mul(10_000_000)?;
    let filetime = FileTime {
        dw_low_date_time: (filetime_100ns & 0xFFFF_FFFF) as u32,
        dw_high_date_time: ((filetime_100ns >> 32) & 0xFFFF_FFFF) as u32,
    };
    let mut st = SystemTimeWin::default();
    if unsafe { FileTimeToSystemTime(&filetime, &mut st) } == 0 {
        return None;
    }
    if st.year < 1601 || st.year > 30827 {
        return None; // desbordamiento: Python devuelve s[:40]
    }
    Some(format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        st.year, st.month, st.day, st.hour, st.minute, st.second
    ))
}

/// Extrae «YYYY-MM-DDTHH:MM:SS» de un ISO 8601 con prefijo
/// `^(\d{4}-\d{2}-\d{2})[T ](\d{2}:\d{2})(?::(\d{2}))?` (seconds opcionales;
/// fracción/desplazamiento se descartan, como en Python).
fn parsear_fecha_iso(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    // Fecha: 4 dígitos, '-', 2, '-', 2.
    if bytes.len() < 10 {
        return None;
    }
    if !bytes[..4].iter().all(|b| b.is_ascii_digit())
        || bytes[4] != b'-'
        || !bytes[5..7].iter().all(|b| b.is_ascii_digit())
        || bytes[7] != b'-'
        || !bytes[8..10].iter().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    // Separador T o espacio (fuera de rango => None, como el `s.get(10)?`).
    let sep = bytes.get(10).copied()? as char;
    if sep != 'T' && sep != ' ' {
        return None;
    }
    // HH:MM.
    if bytes.len() < 16
        || !bytes[11..13].iter().all(|b| b.is_ascii_digit())
        || bytes[13] != b':'
        || !bytes[14..16].iter().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let fecha = &s[..10];
    let hora = &s[11..16];
    // Segundos opcionales.
    let segundos = if bytes.len() >= 19
        && bytes[16] == b':'
        && bytes[17..19].iter().all(|b| b.is_ascii_digit())
    {
        &s[17..19]
    } else {
        "00"
    };
    Some(format!("{fecha}T{hora}:{segundos}"))
}

/// Últimos eventos críticos (41/1001/4101/6008): lista o [] (nunca lanza).
///
/// Una sola llamada a PowerShell (sin shell) con Get-WinEvent sobre los
/// registros System y Application y ConvertTo-Json -Compress. Con UN evento
/// ConvertTo-Json devuelve un objeto único; con varios, una lista: ambos
/// casos se normalizan con `a_lista`. Ante salida vacía, JSON inválido, ids
/// unusables o error del subproceso devuelve [] — el endpoint
/// /api/sistema/diagnostico jamás falla por esta consulta.
///
/// `limite` se acota a 1..50 (Get-WinEvent trae los más recientes; aquí se
/// reordenan por fecha descendente y se recortan).
pub fn obtener_eventos_criticos(limite: i64) -> Vec<Value> {
    let limite = if limite <= 0 {
        return Vec::new();
    } else {
        limite.min(50)
    };

    // v1.4.0 (micro-fix UTF-8): se fuerza [Console]::OutputEncoding a UTF-8
    // ANTES de cualquier consulta para que las marcas direccionales
    // «\u200e»/«\u200f» lleguen intactas al limpiador (sin ello la consola
    // del subproceso las convierte en signos «?» literales).
    let script = format!(
        "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8;\
         $ErrorActionPreference='SilentlyContinue';\
         $f=@{{LogName='System','Application';ID=41,1001,4101,6008}};\
         $e=@(Get-WinEvent -FilterHashtable $f -MaxEvents {limite} \
          | Select-Object TimeCreated,Id,ProviderName,LevelDisplayName,Message);\
         if($e.Count){{$e | ConvertTo-Json -Compress}}"
    );

    // El visor nunca rompe el endpoint: cualquier fallo => [].
    let texto = match api_common::ps_ejecutar(&script, Duration::from_secs(90)) {
        Ok(out) => out.trim().to_string(),
        Err(_) => return Vec::new(),
    };
    if texto.is_empty() {
        return Vec::new();
    }
    let datos = serde_json::from_str::<Value>(&texto)
        .ok()
        .or_else(|| api_common::extraer_json_lista(&texto));
    let mut eventos: Vec<Value> = Vec::new();
    for crudo in api_common::a_lista(datos.as_ref()) {
        if let Some(ev) = mapear_evento(&crudo) {
            eventos.push(ev);
        }
    }
    // Orden estable por fecha_iso descendente (como Python:
    // sort(key=fecha_iso or "", reverse=True)).
    eventos.sort_by(|a, b| {
        let fa = a.get("fecha_iso").and_then(|v| v.as_str()).unwrap_or("");
        let fb = b.get("fecha_iso").and_then(|v| v.as_str()).unwrap_or("");
        fb.cmp(fa)
    });
    eventos.truncate(limite as usize);
    eventos
}

// ---------------------------------------------------------------------------
// Handlers HTTP (contratos exactos de AAL/static/app.js)
// ---------------------------------------------------------------------------

/// Handle de la app Tauri registrado en `setup()` (necesario para el apagado
/// limpio tras re-elevar: el servidor HTTP no tiene acceso al app).
static APP_HANDLE: std::sync::OnceLock<tauri::AppHandle> = std::sync::OnceLock::new();

/// Registra el handle de la app (llamar desde `setup()` de `main.rs`).
pub fn registrar_app_handle(app: &tauri::AppHandle) {
    let _ = APP_HANDLE.set(app.clone());
}

/// `GET /api/sistema/diagnostico`: resumen rápido + eventos críticos. Solo
/// lectura; Get-WinEvent puede tardar unos segundos, se protege con
/// `bloqueante`. Nunca falla por la consulta de eventos.
pub async fn api_diagnostico() -> axum::response::Response {
    match api_common::bloqueante(|| {
        let eventos = obtener_eventos_criticos(15);
        let resumen = obtener_resumen_sistema();
        (eventos, resumen)
    })
    .await
    {
        Ok((eventos, resumen)) => {
            let total_eventos = eventos.len();
            api_common::json_resp(json!({
                "ok": true,
                "resumen": resumen,
                "eventos": eventos,
                "total_eventos": total_eventos,
            }))
        }
        Err(e) => {
            eprintln!("[dstforge] diagnostico: error inesperado: {e}");
            api_common::json_error(500, "Error interno del servidor")
        }
    }
}

/// `POST /api/sistema/elevar`: elevación UAC opcional. Si el proceso ya es
/// administrador se responde {ok, ya_admin} sin hacer nada; si no, se pide a
/// Windows el relanzamiento elevado vía ShellExecuteW("runas") (el aviso de
/// UAC lo gestiona el SO: si el usuario lo cancela, relanzado=false y nada
/// se rompe). La CSRF ya la aplicó `seguridad_post`.
pub async fn api_elevar(
    axum::extract::State(estado): axum::extract::State<
        std::sync::Arc<crate::server::EstadoServidor>,
    >,
    headers: axum::http::HeaderMap,
) -> axum::response::Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    if config::es_admin() {
        api_common::escribir_log(&[
            "elevar: petición recibida, el proceso ya está elevado \
             (ya_admin=true)"
                .to_string(),
        ]);
        return api_common::json_resp(json!({ "ok": true, "ya_admin": true }));
    }
    // El prompt UAC espera a que el usuario responda: se ejecuta fuera del
    // runtime async (`bloqueante`), como el resto de llamadas bloqueantes.
    // El código es el RAW de ShellExecuteW (> 32 = relanzamiento solicitado).
    let code = api_common::bloqueante(api_common::solicitar_elevacion_uac)
        .await
        .unwrap_or(-1);
    eprintln!("[dstforge] elevar ShellExecuteW -> code={code}");
    let relanzado = code > 32;
    api_common::escribir_log(&[format!(
        "elevar: petición recibida en modo estándar; ShellExecuteW(runas) code={code} ({})",
        if relanzado { "solicitado OK" } else { "FALLÓ (cancelado o impedido)" }
    )]);
    // JSON controlado en ambos casos: `relanzado=false` (code <= 32) no cierra
    // la app; `relanzado=true` (code > 32) responde primero y cierra ~400 ms
    // después para no disputar la carpeta de datos de WebView2 con la
    // instancia elevada.
    let respuesta = api_common::json_resp(json!({
        "ok": true,
        "relanzado": relanzado,
        "code": code,
        "mensaje": if relanzado {
            "DSTForge se relanzará como administrador: acepta el aviso de \
             control de cuentas de usuario (UAC) de Windows."
        } else {
            "No se pudo relanzar como administrador: el aviso de UAC se \
             canceló o el sistema lo impide."
        },
    }));
    if relanzado {
        match APP_HANDLE.get() {
            Some(app) => {
                let app_clone = app.clone();
                let _ = app.run_on_main_thread(move || {
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(400));
                        app_clone.exit(0);
                    });
                });
            }
            None => {
                // Servidor HTTP standalone (sin ventana Tauri): apagado directo.
                std::thread::spawn(|| {
                    std::thread::sleep(std::time::Duration::from_millis(400));
                    std::process::exit(0);
                });
            }
        }
    }
    respuesta
}

// ---------------------------------------------------------------------------
// Pruebas unitarias (contratos de parsing/normalización, sin FFI ni I/O)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod pruebas {
    use super::*;
    // v2.2 I2: estas utilidades viven ahora en api_common (copia única).
    use crate::api_common::{a_lista, extraer_json_lista, indice_cierre_json};

    #[test]
    fn uptime_formatea_unidades_cero() {
        assert_eq!(formatear_uptime(None), "—");
        assert_eq!(formatear_uptime(Some(0)), "0m");
        assert_eq!(formatear_uptime(Some(59_999)), "0m");
        assert_eq!(formatear_uptime(Some(60_000)), "1m");
        assert_eq!(formatear_uptime(Some(3_540_000)), "59m");
        assert_eq!(formatear_uptime(Some(3_600_000)), "1h 0m");
        assert_eq!(formatear_uptime(Some(86_400_000)), "1d 0m");
        // «2d 5h 14m» del docstring.
        assert_eq!(
            formatear_uptime(Some(((2 * 24 + 5) * 60 + 14) * 60_000)),
            "2d 5h 14m"
        );
    }

    #[test]
    fn edicion_win11_se_normaliza_segun_build() {
        assert_eq!(
            normalizar_edicion_win11("Windows 10 Pro", "22631.4317"),
            "Windows 11 Pro"
        );
        // Build < 22000: intacto.
        assert_eq!(
            normalizar_edicion_win11("Windows 10 Pro", "19045.2311"),
            "Windows 10 Pro"
        );
        // Edición ajena: intacta.
        assert_eq!(
            normalizar_edicion_win11("Windows Server 2022", "20348.1"),
            "Windows Server 2022"
        );
        // Build no numérico: intacto.
        assert_eq!(
            normalizar_edicion_win11("Windows 10 Pro", "abc"),
            "Windows 10 Pro"
        );
    }

    #[test]
    fn fecha_net_parsea_ms_con_sufijo_opcional() {
        assert_eq!(parsear_fecha_net("/Date(1797069862760)/"), Some(1797069862760));
        assert_eq!(parsear_fecha_net("/Date(-42)/"), Some(-42));
        assert_eq!(parsear_fecha_net("/Date(123+0200)/"), Some(123));
        // Formas inválidas: None.
        assert_eq!(parsear_fecha_net("/Date(abc)/"), None);
        assert_eq!(parsear_fecha_net("/Date(123)/x"), None);
        assert_eq!(parsear_fecha_net("/Date(123+02)/"), None);
        assert_eq!(parsear_fecha_net("2026-05-01T12:00:00"), None);
    }

    #[test]
    fn fecha_iso_recorta_a_segundos() {
        assert_eq!(
            parsear_fecha_iso("2026-05-01T12:00:00"),
            Some("2026-05-01T12:00:00".into())
        );
        assert_eq!(
            parsear_fecha_iso("2026-05-01 12:00"),
            Some("2026-05-01T12:00:00".into())
        );
        assert_eq!(
            parsear_fecha_iso("2026-05-01T12:00:00.1234567+02:00"),
            Some("2026-05-01T12:00:00".into())
        );
        assert_eq!(parsear_fecha_iso("2026-05-01"), None);
        assert_eq!(parsear_fecha_iso("no es fecha"), None);
    }

    #[test]
    fn fecha_desconocida_se_recorta_a_40() {
        let largo: String = "x".repeat(100);
        assert_eq!(parsear_fecha(Some(&json!(largo))).chars().count(), 40);
        assert_eq!(parsear_fecha(Some(&json!(""))), "");
        assert_eq!(parsear_fecha(None), "");
    }

    #[test]
    fn marcas_invisibles_se_eliminan() {
        // LRM/RLM/ZWSP se eliminan; tab y saltos se conservan.
        let sucio = "\u{200e}12/\u{200f}12/\u{200b}2026\t\n";
        assert_eq!(limpiar_marcas_invisibles(sucio), "12/12/2026\t\n");
        // Controles C0 se eliminan.
        assert_eq!(limpiar_marcas_invisibles("a\u{0000}b\u{0007}c"), "abc");
    }

    #[test]
    fn espacios_se_colapsan_como_python_split() {
        assert_eq!(colapsar_espacios("  a   b\tc\n  "), "a b c");
        assert_eq!(colapsar_espacios(""), "");
        assert_eq!(colapsar_espacios("solo"), "solo");
    }

    #[test]
    fn mensaje_largo_se_trunca_con_elipsis() {
        let largo = "x".repeat(300);
        let crudo = json!({"Id": 4101, "Message": largo});
        let ev = mapear_evento(&crudo).unwrap();
        let mensaje = ev["mensaje"].as_str().unwrap();
        assert_eq!(mensaje.chars().count(), LIMITE_MENSAJE);
        assert!(mensaje.ends_with('…'));
    }

    #[test]
    fn mapear_evento_usa_info_por_id_y_fallback_proveedor() {
        let ev = mapear_evento(&json!({"Id": 41, "Message": "pánico"})).unwrap();
        assert_eq!(ev["categoria"], "Kernel-Power");
        assert_eq!(ev["severidad"], "crítica");
        assert_eq!(ev["mensaje"], "pánico");

        // Id desconocido: categoría = ProviderName o «Evento del sistema».
        let ev2 =
            mapear_evento(&json!({"Id": 9999, "ProviderName": "MiProv"})).unwrap();
        assert_eq!(ev2["categoria"], "MiProv");
        let ev3 = mapear_evento(&json!({"Id": 9999})).unwrap();
        assert_eq!(ev3["categoria"], "Evento del sistema");
        assert_eq!(ev3["severidad"], "crítica");

        // Sin Id usable: None.
        assert!(mapear_evento(&json!({"Message": "x"})).is_none());
        // No-dict: None.
        assert!(mapear_evento(&json!(["x"])).is_none());
    }

    #[test]
    fn a_lista_normaliza_objeto_uno_o_varios() {
        assert!(a_lista(None).is_empty());
        assert!(a_lista(Some(&json!(42))).is_empty());
        let uno = a_lista(Some(&json!({"Id": 41})));
        assert_eq!(uno.len(), 1);
        let varios = a_lista(Some(&json!([{"Id": 41}, "basura", {"Id": 6008}])));
        assert_eq!(varios.len(), 2);
    }

    #[test]
    fn extraer_json_lista_encuentra_bloque_completo() {
        let texto = "ruido antes [{\"a\":1},{\"a\":2}] ruido después";
        let valor = extraer_json_lista(texto).unwrap();
        assert_eq!(valor.as_array().unwrap().len(), 2);
        // Llave dentro de cadena no confunde el balance.
        let texto2 = "x {\"C:\\\\Startup\\\\App [2026].lnk\": \"C:\\\\app.exe\"} y";
        let valor2 = extraer_json_lista(texto2).unwrap();
        assert!(valor2.is_object());
        assert_eq!(extraer_json_lista("sin json"), None);
    }

    #[test]
    fn indice_cierre_balancea_corchetes_y_cadenas() {
        // Devuelve el ÍNDICE del carácter de cierre (se usa texto[pos..=cierre]).
        let texto = "[{\"k\":\"]\"}]";
        assert_eq!(indice_cierre_json(texto, 0), Some(10));
        assert_eq!(indice_cierre_json("{\"a\":1}", 0), Some(6));
        assert_eq!(indice_cierre_json("[1,2", 0), None);
    }

    #[test]
    fn filetime_epoch_local_convierte_a_hora_local() {
        // 2026-05-01T12:00:00 UTC = 1777636800 s de epoch.
        let ms = 1_777_636_800_000i64;
        let local = filetime_epoch_local(ms).unwrap();
        // La hora local depende de la máquina: solo se verifica el formato
        // (con husos hasta UTC+14 el día es 2026-05-01 o 2026-05-02).
        assert_eq!(local.len(), 19);
        assert!(
            local.starts_with("2026-05-01T") || local.starts_with("2026-05-02T"),
            "fecha inesperada: {local}"
        );
        // Epoch negativo: None (Python lanza OverflowError).
        assert!(filetime_epoch_local(-1).is_none());
    }

    #[test]
    fn bateria_escritorio_sin_flag_128() {
        // BatteryFlag == 128 (BATERIA_SIN_BATERIA): sin batería, porcentaje
        // null y «cargando» false AUNQUE el percent venga con basura.
        let v = normalizar_bateria(0x80, 42, 1);
        assert_eq!(v["presente"], false);
        assert_eq!(v["porcentaje"], Value::Null);
        assert_eq!(v["cargando"], false);
        // Igual con flag 0x80|0x20 (carga + sin batería): gana «sin batería».
        let v2 = normalizar_bateria(0xA0, 255, 0);
        assert_eq!(v2["presente"], false);
        assert_eq!(v2["porcentaje"], Value::Null);
        assert_eq!(v2["cargando"], false);
    }

    #[test]
    fn bateria_percent_255_es_desconocido() {
        // BatteryLifePercent == 255 (PERCENTAGE_UNKNOWN): presente pero
        // porcentaje null.
        let v = normalizar_bateria(0x01, 0xFF, 1);
        assert_eq!(v["presente"], true);
        assert_eq!(v["porcentaje"], Value::Null);
        // Con percent > 100 (pero < 255) se recorta a 100.
        let v2 = normalizar_bateria(0x01, 130, 1);
        assert_eq!(v2["porcentaje"], json!(100));
    }

    /// IMP-08: la carga se detecta con ACLineStatus=1 (AC) y el flag de
    /// carga documentado (0x08), no con ACLineStatus=0 ni con 0x20.
    #[test]
    fn bateria_cargando_solo_con_ac_linea_y_flag_carga() {
        // Flag de carga (0x08) + enchufado (ACLineStatus=1) => cargando:true.
        let v = normalizar_bateria(0x08, 50, 1);
        assert_eq!(v["cargando"], true);
        // Flag de carga + funcionando con batería (ACLineStatus=0) => false.
        let v2 = normalizar_bateria(0x08, 50, 0);
        assert_eq!(v2["cargando"], false);
        // Sin flag de carga + enchufado => false.
        let v3 = normalizar_bateria(0x01, 50, 1);
        assert_eq!(v3["cargando"], false);
        // El flag 0x20 (el que se usaba antes) ya no marca carga.
        let v4 = normalizar_bateria(0x20, 50, 1);
        assert_eq!(v4["cargando"], false);
        // Percent normal se conserva.
        assert_eq!(v["porcentaje"], json!(50));
    }

    /// IMP-08: GUID del plan «Ahorro de energía» (Power saver) de Windows.
    #[test]
    fn guid_plan_ahorro_es_el_estandar() {
        assert_eq!(
            GUID_PLAN_AHORRO,
            "a1841308-3541-4fab-bc81-f71556f20b4a"
        );
    }

    // --- v2.2 lote 9: salud de batería (parser PURO del XML de powercfg) ---

    /// v2.2 lote 9: XML real de `powercfg /batteryreport /xml` (atributo
    /// mWh + CYCLE COUNT como texto) se parsea completo.
    #[test]
    fn bateria_xml_formato_windows_completo() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<BatteryReport xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
  <SESSION ID="WIN8-WINDOWS" />
  <INSTALLED BATTERIES>
    <BATTERY>
      <DESIGN CAPACITY mWh="54000"></DESIGN CAPACITY>
      <FULL CHARGE CAPACITY mWh="41040"></FULL CHARGE CAPACITY>
      <CYCLE COUNT>312</CYCLE COUNT>
    </BATTERY>
  </INSTALLED BATTERIES>
  <BATTERY USAGE>
    <ENTRY LEVEL="High">
      <DESIGN CAPACITY mWh="54000"></DESIGN CAPACITY>
    </ENTRY>
  </BATTERY USAGE>
</BatteryReport>"#;
        let s = parsear_bateria_xml(xml);
        assert_eq!(s.capacidad_diseno_mwh, Some(54000));
        assert_eq!(s.capacidad_actual_mwh, Some(41040));
        assert_eq!(s.ciclos, Some(312));
        // Redondo de 41040*100/54000 = 76.0
        assert_eq!(s.salud_pct, Some(76));
    }

    /// v2.2 lote 9: la forma camelCase `<DesignCapacity>` (valor como texto)
    /// también se parsea, sin distinguir mayúsculas.
    #[test]
    fn bateria_xml_forma_camelcase() {
        let xml = "<BatteryReport><DesignCapacity>50000</DesignCapacity>\
<FullChargeCapacity>45000</FullChargeCapacity><CycleCount>100</CycleCount></BatteryReport>";
        let s = parsear_bateria_xml(xml);
        assert_eq!(s.capacidad_diseno_mwh, Some(50000));
        assert_eq!(s.capacidad_actual_mwh, Some(45000));
        assert_eq!(s.ciclos, Some(100));
        assert_eq!(s.salud_pct, Some(90));
    }

    /// v2.2 lote 9: valores «-»/ausentes => None; sin capacidades, salud
    /// None; texto vacío => struct por defecto (nunca lanza).
    #[test]
    fn bateria_xml_valores_faltantes_o_basura() {
        // Ciclo desconocido («-») y sin capacidad de carga completa.
        let xml = "<BatteryReport><DesignCapacity>50000</DesignCapacity>\
<CycleCount>-</CycleCount></BatteryReport>";
        let s = parsear_bateria_xml(xml);
        assert_eq!(s.capacidad_diseno_mwh, Some(50000));
        assert_eq!(s.capacidad_actual_mwh, None);
        assert_eq!(s.ciclos, None);
        assert_eq!(s.salud_pct, None, "sin ambas capacidades no hay salud");

        // Diseño 0: divide por cero evitado => salud None.
        let s2 = parsear_bateria_xml(
            "<BatteryReport><DesignCapacity>0</DesignCapacity>\
<FullChargeCapacity>0</FullChargeCapacity></BatteryReport>",
        );
        assert_eq!(s2.salud_pct, None);

        // Vacío y basura: todo None, sin panic.
        let s3 = parsear_bateria_xml("");
        assert_eq!(s3, SaludBateria::default());
        assert_eq!(parsear_bateria_xml("<no es xml").capacidad_diseno_mwh, None);
    }

    /// v2.2 lote 9: el redondo de la salud no se pasa de 100 por truncamiento
    /// y usa aritmética saturante (sin panic en valores grandes).
    #[test]
    fn bateria_salud_redondo_y_saturacion() {
        let s = parsear_bateria_xml(
            "<BatteryReport><DesignCapacity>300</DesignCapacity>\
<FullChargeCapacity>300</FullChargeCapacity></BatteryReport>",
        );
        assert_eq!(s.salud_pct, Some(100));
        let s2 = parsear_bateria_xml(
            "<BatteryReport><DesignCapacity>7</DesignCapacity>\
<FullChargeCapacity>5</FullChargeCapacity></BatteryReport>",
        );
        assert_eq!(s2.salud_pct, Some(71), "redondo de 5*100/7 = 71.43");
    }
}