//! DSTForge v2.0.0 — pestaña «Sistema»: gestor de inicio de Windows,
//! mantenimiento asíncrono (SFC / DISM / WinSxS) y Centro de Rescate.
//!
//! Réplica en Rust de `core/sistema.py` (gestor de inicio + mantenimiento),
//! `core/diagnostico.py` (acciones de rescate) y los handlers de
//! `limpieza.py` (`/api/sistema/inicio`, `/api/sistema/mantenimiento/*`,
//! `/api/sistema/rescate`).
//!
//! El gestor de inicio cubre las tres fuentes reales de Windows:
//!   * claves Run del Registro (HKCU, HKLM y WOW6432Node) — vía PowerShell;
//!   * carpetas físicas de Inicio (usuario y «Todos los usuarios»);
//!   * tareas del Programador de tareas con disparador «Al iniciar sesión»
//!     (excluyendo el núcleo \\Microsoft\\ por doble seguridad).
//!
//! Catálogos CERRADOS: mantenimiento (sfc/dism_check/dism_scan/dism_restore/
//! winsxs) y rescate (reiniciar_explorer/reiniciar_audio/limpiar_cache_iconos/
//! purgar_windows_update). Nunca se aceptan comandos arbitrarios.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::api_common;
// v2.2 I2: utilidades JSON/salida unificadas en api_common (copia única).
use crate::api_common::{a_lista, extraer_json_lista, limpiar_salida};
use crate::config;

// ---------------------------------------------------------------------------
// Helpers compartidos (réplicas de core/utils.py)
// ---------------------------------------------------------------------------

/// SHA-1 mínimo (sin dependencias externas): mismos dígitos hex que
/// `hashlib.sha1(...).hexdigest()` de la versión Python.
fn sha1_hex(datos: &[u8]) -> String {
    let mut h: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let largo_bits = (datos.len() as u64).wrapping_mul(8);
    let mut msg = datos.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&largo_bits.to_be_bytes());
    for bloque in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(bloque[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let tmp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = tmp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

/// Id estable y único para una entrada de inicio (hash corto SHA-1, 12 hex):
/// `sha1("{colmena}|{subclave}|{nombre}")[:12]`.
fn id_entrada_inicio(base: &str) -> String {
    sha1_hex(base.as_bytes()).chars().take(12).collect()
}

/// Escribe `datos` como JSON en `ruta` delegando en la utilidad única del
/// proyecto (`api_common::escribir_json_atomico`). Conserva la firma previa:
/// devuelve true si se escribió, nunca lanza.
pub(crate) fn escribir_json_atomico(ruta: &std::path::Path, datos: &Value) -> bool {
    match serde_json::to_string_pretty(datos) {
        Ok(texto) => crate::api_common::escribir_json_atomico(ruta, &texto).is_ok(),
        Err(_) => false,
    }
}

/// Ruta de `dstforge_startup_backup.json` (carpeta de datos activa).
fn ruta_respaldos_startup() -> std::path::PathBuf {
    config::directorio_datos().join("dstforge_startup_backup.json")
}

/// Segundos desde el epoch (epoch float, como `time.time()` de Python).
pub(crate) fn ahora_epoch() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Redondea a 1 decimal como `round(x, 1)` de Python.
pub(crate) fn redondear_1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// Ejecuta un script PowerShell devolviendo `(rc, stdout, stderr)` (misma
/// semántica que `_run_ps` de AAL: salida conservada ante rc != 0).
pub(crate) fn ps_script(script: &str, timeout: Duration) -> (i32, String, String) {
    crate::red::ejecutar_proceso_publico(
        "powershell.exe",
        &[
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ],
        timeout,
    )
}

/// Escapa comillas simples duplicándolas (regla de PowerShell usada en todos
/// los scripts interpolados de la versión Python).
pub(crate) fn escapa_ps(texto: &str) -> String {
    texto.replace('\'', "''")
}

// ---------------------------------------------------------------------------
// 1) Gestor de inicio de Windows (Registro + carpetas + tareas)
// ---------------------------------------------------------------------------

/// Claves Run leídas al enumerar el inicio automático:
/// (etiqueta de colmena, subclave, requiere administrador para escribir).
const INICIO_CLAVES: [(&str, &str, bool); 3] = [
    (
        "HKCU",
        "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
        false,
    ),
    (
        "HKLM",
        "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
        true,
    ),
    (
        "HKLM",
        "Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Run",
        true,
    ),
];

/// Carpeta física de inicio del ámbito indicado:
/// Usuario -> %APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup
/// Sistema -> %PROGRAMDATA%\Microsoft\Windows\Start Menu\Programs\StartUp
fn ruta_carpeta_inicio(ambito: &str) -> std::path::PathBuf {
    let base = if ambito == "Sistema" {
        std::env::var("PROGRAMDATA").unwrap_or_else(|_| "C:\\ProgramData".to_string())
    } else {
        std::env::var("APPDATA").unwrap_or_else(|_| {
            let perfil = std::env::var("USERPROFILE").unwrap_or_else(|_| ".".to_string());
            format!("{perfil}\\AppData\\Roaming")
        })
    };
    std::path::Path::new(&base)
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("Startup")
}

/// Lee el respaldo de entradas deshabilitadas; devuelve [] si no existe.
pub(crate) fn leer_respaldo_inicio() -> Vec<Value> {
    let Ok(texto) = std::fs::read_to_string(ruta_respaldos_startup()) else {
        return Vec::new();
    };
    match serde_json::from_str::<Value>(&texto) {
        Ok(Value::Array(items)) => items.into_iter().filter(|e| e.is_object()).collect(),
        _ => Vec::new(),
    }
}

/// Sobrescribe el respaldo JSON (patrón escribir y renombrar).
fn guardar_respaldo_inicio(entradas: &[Value]) -> bool {
    escribir_json_atomico(&ruta_respaldos_startup(), &Value::Array(entradas.to_vec()))
}

/// Lee las entradas activas de inicio automático del Registro (nunca lanza)
/// de forma nativa vía `crate::win_reg::enumerar_valores` sobre las tres
/// claves Run.
fn listar_inicios_registro() -> Vec<Value> {
    let mut entradas = Vec::new();
    for (colmena, subclave, requiere_admin) in INICIO_CLAVES {
        for (nombre_raw, tipo, comando) in crate::win_reg::enumerar_valores(colmena, subclave) {
            let nombre = nombre_raw.trim().to_string();
            if nombre.is_empty() {
                continue;
            }
            let id = id_entrada_inicio(&format!("{colmena}|{subclave}|{nombre}"));
            entradas.push(json!({
                "id": id,
                "nombre": nombre,
                "comando": comando,
                "origen": "registro",
                "colmena": colmena,
                "subclave": subclave,
                "tipo": tipo,
                "estado": "activo",
                "ambito": if colmena == "HKLM" { "Sistema" } else { "Usuario" },
                "requiere_admin": requiere_admin,
            }));
        }
    }
    entradas
}

/// Resuelve los destinos de archivos `.lnk` mediante COM nativo (`IShellLinkW` +
/// `IPersistFile`). Ante cualquier fallo en un `.lnk` concreto lo omite sin
/// fallar ni entrar en pánico: el comando mostrado pasa a ser la ruta propia
/// del `.lnk`. Nunca lanza.
fn resolver_objetivos_lnk(rutas: &[String]) -> std::collections::HashMap<String, String> {
    let mut mapa = std::collections::HashMap::new();
    let lnks: Vec<&String> = rutas
        .iter()
        .filter(|r| r.to_lowercase().ends_with(".lnk"))
        .collect();
    if lnks.is_empty() {
        return mapa;
    }

    #[cfg(windows)]
    {
        use windows::core::{Interface, PCWSTR};
        use windows::Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
            COINIT_APARTMENTTHREADED, STGM_READ,
        };
        use windows::Win32::UI::Shell::{IShellLinkW, ShellLink, SLGP_RAWPATH};

        // Guard RAII: solo llama a CoUninitialize si CoInitializeEx devolvió
        // S_OK o S_FALSE (`is_ok()`), nunca ante RPC_E_CHANGED_MODE.
        struct ComGuard(bool);
        impl Drop for ComGuard {
            fn drop(&mut self) {
                if self.0 {
                    unsafe {
                        CoUninitialize();
                    }
                }
            }
        }

        let _com = ComGuard(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok());

        for ruta in lnks {
            let Ok(link): Result<IShellLinkW, _> =
                (unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) })
            else {
                continue;
            };
            let Ok(persist): Result<IPersistFile, _> = link.cast() else {
                continue;
            };
            let ruta_w: Vec<u16> = ruta.encode_utf16().chain(std::iter::once(0)).collect();
            if unsafe { persist.Load(PCWSTR::from_raw(ruta_w.as_ptr()), STGM_READ) }.is_err() {
                continue;
            }

            let mut target_buf = [0u16; 1024];
            if unsafe { link.GetPath(&mut target_buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32) }
                .is_err()
            {
                continue;
            }
            let target_len = target_buf
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(target_buf.len());
            let target = String::from_utf16_lossy(&target_buf[..target_len])
                .trim()
                .to_string();
            if target.is_empty() {
                continue;
            }

            let mut args_buf = [0u16; 1024];
            let args = if unsafe { link.GetArguments(&mut args_buf) }.is_ok() {
                let args_len = args_buf
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(args_buf.len());
                String::from_utf16_lossy(&args_buf[..args_len])
                    .trim()
                    .to_string()
            } else {
                String::new()
            };

            let valor = if args.is_empty() {
                target
            } else {
                format!("{target} {args}")
            };
            mapa.insert(ruta.clone(), valor);
        }
    }

    mapa
}

/// Elementos de inicio activos de las carpetas físicas (nunca lanza): todos
/// los archivos de las carpetas de Inicio de usuario y de «Todos los
/// usuarios» (excepto desktop.ini y subcarpetas).
fn listar_inicios_carpeta() -> Vec<Value> {
    let mut crudos: Vec<(String, bool, String, String)> = Vec::new(); // (ambito, requiere_admin, archivo, ruta)
    let mut rutas_lnk: Vec<String> = Vec::new();
    for (_var, ambito, requiere_admin) in [
        ("APPDATA", "Usuario", false),
        ("PROGRAMDATA", "Sistema", true),
    ] {
        let carpeta = ruta_carpeta_inicio(ambito);
        let Ok(lectura) = std::fs::read_dir(&carpeta) else {
            continue;
        };
        let mut nombres: Vec<(String, std::path::PathBuf)> = lectura
            .filter_map(|e| e.ok())
            .map(|e| {
                let nombre = e.file_name().to_string_lossy().to_string();
                let ruta = e.path();
                (nombre, ruta)
            })
            .filter(|(nombre, ruta)| nombre.to_lowercase() != "desktop.ini" && ruta.is_file())
            .collect();
        nombres.sort_by_key(|a| a.0.to_lowercase());
        for (nombre, ruta) in nombres {
            let ruta_str = ruta.to_string_lossy().to_string();
            if ruta_str.to_lowercase().ends_with(".lnk") {
                rutas_lnk.push(ruta_str.clone());
            }
            crudos.push((ambito.to_string(), requiere_admin, nombre, ruta_str));
        }
    }
    let objetivos = resolver_objetivos_lnk(&rutas_lnk);
    let mut entradas = Vec::new();
    for (ambito, requiere_admin, archivo, ruta) in crudos {
        let id = id_entrada_inicio(&format!("CARPETA|{ambito}|{ruta}"));
        let comando = objetivos
            .get(&ruta)
            .cloned()
            .unwrap_or_else(|| ruta.clone());
        entradas.push(json!({
            "id": id,
            "nombre": archivo,
            "comando": comando,
            "origen": "carpeta",
            "estado": "activo",
            "ambito": ambito,
            "requiere_admin": requiere_admin,
            "ruta": ruta,
            "archivo": archivo,
        }));
    }
    entradas
}

/// Tareas con disparador «Al iniciar sesión», fuera del núcleo Microsoft
/// (doble seguridad: el script PS ya excluye \\Microsoft\\* y aquí se vuelve
/// a excluir). Nunca lanza: ante un fallo devuelve [].
fn listar_tareas_logon() -> Vec<Value> {
    let script = "$ErrorActionPreference='SilentlyContinue';$r=@();\
        foreach($t in @(Get-ScheduledTask)){\
          if(-not @($t.Triggers | Where-Object { $_.CimClass.CimClassName -eq 'MSFT_LogonTrigger' }).Count){ continue };\
          if([string]$t.TaskPath -like '\\Microsoft\\*'){ continue };\
          $o=[ordered]@{};\
          $o.PATH=[string]$t.TaskPath;\
          $o.NAME=[string]$t.TaskName;\
          $o.STATE=[string]$t.State;\
          $o.USER=[string]$t.Principal.UserId;\
          $o.CMD=((@($t.Actions) | ForEach-Object { ([string]$_.Execute) + ' ' + [string]$_.Arguments }).Trim() -join ' | ');\
          $r+=$o};\
        ConvertTo-Json -InputObject $r -Depth 3 -Compress";
    let (_rc, out, _err) = ps_script(script, Duration::from_secs(120));
    if out.trim().is_empty() {
        return Vec::new();
    }
    let Some(datos) = extraer_json_lista(out.trim()) else {
        return Vec::new();
    };
    let usuario_actual = std::env::var("USERNAME").unwrap_or_default().to_lowercase();
    let mut tareas = Vec::new();
    for t in a_lista(Some(&datos)) {
        let ruta_tarea = {
            let v = t.get("PATH").and_then(Value::as_str).unwrap_or("").trim();
            if v.is_empty() {
                "\\"
            } else {
                v
            }
        }
        .to_string();
        // Doble seguridad: excluir también aquí el núcleo Microsoft.
        let bajo = ruta_tarea.to_lowercase();
        if bajo == "\\microsoft" || bajo.starts_with("\\microsoft\\") {
            continue;
        }
        let nombre = t
            .get("NAME")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if nombre.is_empty() {
            continue;
        }
        let usuario = t.get("USER").and_then(Value::as_str).unwrap_or("").trim();
        let base_usuario = usuario
            .rsplit('\\')
            .next()
            .unwrap_or(usuario)
            .to_lowercase();
        let ambito = if !usuario_actual.is_empty() && base_usuario == usuario_actual {
            "Usuario"
        } else {
            "Sistema"
        };
        let estado = if t
            .get("STATE")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_lowercase()
            == "disabled"
        {
            "deshabilitado"
        } else {
            "activo"
        };
        let id = id_entrada_inicio(&format!("TAREA|{ruta_tarea}|{nombre}"));
        tareas.push(json!({
            "id": id,
            "nombre": nombre,
            "comando": t.get("CMD").and_then(Value::as_str).unwrap_or("").trim(),
            "origen": "tarea",
            "estado": estado,
            "ambito": ambito,
            "requiere_admin": ambito == "Sistema",
            "task_path": ruta_tarea,
            "task_name": nombre,
        }));
    }
    tareas
}

// ---------------------------------------------------------------------------
// Firma Authenticode de las entradas de inicio (v2.2 lote 10)
// ---------------------------------------------------------------------------
//
// Verificación LOCAL y 100 % offline de cada ejecutable del inicio con
// `WinVerifyTrust` (crate `windows 0.58`): sin CRL ni OCSP, thanks a
// `WTD_REVOKE_NONE` + `WTD_CACHE_ONLY_URL_RETRIEVAL |
// WTD_REVOCATION_CHECK_NONE`. El editor de la firma se lee con
// `CryptQueryObject` + `CertGetNameStringW` (solo datos locales del
// certificado, cero red).
//
// Nota sobre firmas de catálogo (p. ej. `SecurityHealthSystray.exe`):
// `WinVerifyTrust` con `WTD_CHOICE_FILE` también valida la firma de
// catálogo asociada al archivo, así que devuelve ERROR_SUCCESS sin red.
// En esos casos `CryptQueryObject` no encuentra firma incrustada y el
// editor queda `None` (comportamiento documentado, no es un error).

/// Extensiones que identifican un binario PE verificable con Authenticode.
const FIRMA_EXT_OK: [&str; 4] = ["exe", "dll", "sys", "msi"];

/// `TRUST_E_NOSIGNATURE` (0x800B0100): el archivo no lleva firma.
const TRUST_E_NOSIGNATURE: i32 = 0x800B_0100u32 as i32;

/// Expande variables de entorno `%VAR%` de una ruta Windows (p. ej.
/// `%SystemRoot%`, `%ProgramFiles%`, `%LOCALAPPDATA%`). Una `%VAR%` sin
/// cerrar o desconocida se conserva literal (la verificación posterior la
/// marcará «no verificable»).
fn expande_vars_entorno(texto: &str) -> String {
    let mut resultado = String::with_capacity(texto.len());
    let mut resto = texto;
    while let Some(idx) = resto.find('%') {
        resultado.push_str(&resto[..idx]);
        resto = &resto[idx + 1..];
        let Some(fin) = resto.find('%') else {
            resultado.push('%');
            continue;
        };
        let var = &resto[..fin];
        resto = &resto[fin + 1..];
        match std::env::var(var) {
            Ok(valor) => resultado.push_str(&valor),
            Err(_) => {
                resultado.push('%');
                resultado.push_str(var);
                resultado.push('%');
            }
        }
    }
    resultado.push_str(resto);
    resultado
}

/// Extrae la ruta del ejecutable de un comando de inicio y devuelve `None`
/// si no apunta a un binario PE verificable (`.exe/.dll/.sys/.msi`):
///   * ruta entrecomillada con argumentos: `"C:\App\app.exe" --flag`;
///   * ruta sin comillas con espacios internos: `C:\Program Files\App\app.exe --flag`
///     (se acumulan piezas hasta la primera con extensión ejecutable);
///   * ruta directa simple, con expansión posterior de `%VAR%`.
///
/// Scripts (`.bat/.cmd/.vbs/.ps1`), comandos sin extensión y vacíos → `None`.
pub(crate) fn extraer_ejecutable(comando: &str) -> Option<String> {
    let texto = comando.trim();
    if texto.is_empty() {
        return None;
    }
    let bruto: String = if let Some(sin_comilla) = texto.strip_prefix('"') {
        // Ruta entrecomillada: lo que hay dentro de la primera pareja de
        // comillas; el resto (si existe) son argumentos.
        sin_comilla.split_once('"')?.0.to_string()
    } else {
        // Ruta sin comillas: acumular piezas hasta la primera que termine en
        // extensión ejecutable (cubre espacios internos sin comillas).
        let mut piezas: Vec<&str> = Vec::new();
        let mut ruta: Option<String> = None;
        for pieza in texto.split_whitespace() {
            piezas.push(pieza);
            let bajo = pieza.to_lowercase();
            if FIRMA_EXT_OK
                .iter()
                .any(|e| bajo.ends_with(&format!(".{e}")))
            {
                ruta = Some(piezas.join(" "));
                break;
            }
        }
        ruta?
    };
    let ruta = bruto.trim().trim_matches('"').trim().to_string();
    if ruta.is_empty() {
        return None;
    }
    let bajo = ruta.to_lowercase();
    if !FIRMA_EXT_OK
        .iter()
        .any(|e| bajo.ends_with(&format!(".{e}")))
    {
        return None;
    }
    Some(expande_vars_entorno(&ruta))
}

/// Clasifica el código de retorno de `WinVerifyTrust` en un estado estable
/// para la UI: `0` → «valida»; `TRUST_E_NOSIGNATURE` → «sin_firma»;
/// cualquier otro error (firma alterada, revocada en caché, certificado no
/// confiable…) → «invalida».
pub(crate) fn clasificar_estado_wintrust(codigo: i32) -> &'static str {
    match codigo {
        0 => "valida",
        TRUST_E_NOSIGNATURE => "sin_firma",
        _ => "invalida",
    }
}

/// Verifica la firma Authenticode de `ruta` de forma 100 % offline y
/// devuelve `(estado, editor)`; `estado` ∈ `valida | sin_firma | invalida |
/// no_verificable`. Una ruta inexistente es «no_verificable». Nunca lanza.
#[cfg(windows)]
pub(crate) fn verificar_firma_archivo(ruta: &str) -> (&'static str, Option<String>) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Security::WinTrust::{
        WinVerifyTrust, WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0,
        WINTRUST_FILE_INFO, WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_FILE,
        WTD_REVOCATION_CHECK_NONE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY,
        WTD_UI_NONE,
    };

    if !std::path::Path::new(ruta).is_file() {
        return ("no_verificable", None);
    }

    let ruta_ancha: Vec<u16> = ruta.encode_utf16().chain(std::iter::once(0)).collect();
    let mut archivo = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(ruta_ancha.as_ptr()),
        hFile: HANDLE::default(),
        pgKnownSubject: std::ptr::null_mut(),
    };
    let mut datos = WINTRUST_DATA {
        cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
        pPolicyCallbackData: std::ptr::null_mut(),
        pSIPClientData: std::ptr::null_mut(),
        dwUIChoice: WTD_UI_NONE,
        // Sin comprobación de revocación por red (100 % offline).
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 {
            pFile: &mut archivo as *mut WINTRUST_FILE_INFO,
        },
        dwStateAction: WTD_STATEACTION_VERIFY,
        hWVTStateData: HANDLE::default(),
        pwszURLReference: windows::core::PWSTR::null(),
        // URL solo desde caché y sin comprobación de revocación: cero tráfico.
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_REVOCATION_CHECK_NONE,
        dwUIContext: Default::default(),
        pSignatureSettings: std::ptr::null_mut(),
    };
    // SAFETY: `ruta_ancha` es un PCWSTR terminado en NUL y válido durante las
    // dos llamadas; `datos` y `archivo` viven en esta pila; la acción GUID es
    // la constante estática de WinTrust.
    let mut accion = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let codigo = unsafe {
        WinVerifyTrust(
            None,
            &mut accion,
            &mut datos as *mut WINTRUST_DATA as *mut std::ffi::c_void,
        )
    };
    let mut estado = clasificar_estado_wintrust(codigo);
    // CIERRE del estado de WinTrust: SIEMPRE segunda llamada con el mismo
    // `hWVTStateData` para liberar los recursos de WinTrust (sin fugas),
    // aunque la verificación haya devuelto error.
    datos.dwStateAction = WTD_STATEACTION_CLOSE;
    unsafe {
        WinVerifyTrust(
            None,
            &mut accion,
            &mut datos as *mut WINTRUST_DATA as *mut std::ffi::c_void,
        )
    };
    // Medido en Windows 11: los binarios del sistema firmados SOLO por
    // catálogo (cmd.exe, msiexec.exe…) devuelven TRUST_E_NOSIGNATURE con
    // WTD_CHOICE_FILE. Fallback 100 % offline: verificación vía catálogo
    // (CryptCATAdmin* + WTD_CHOICE_CATALOG). Si no hay catálogo o algo
    // falla, se conserva «sin_firma».
    if estado == "sin_firma" {
        if let Some(codigo_cat) = codigo_catalogo_offline(ruta) {
            estado = clasificar_estado_wintrust(codigo_cat);
        }
    }
    // El editor solo se lee de la firma INCRUSTADA; una firma de catálogo
    // deja el editor en None (comportamiento documentado, sin error).
    let editor = if estado == "valida" {
        editor_de_firma(ruta)
    } else {
        None
    };
    (estado, editor)
}

/// Fallback 100 % offline para archivos SIN firma incrustada pero firmados
/// por catálogo de Windows (p. ej. `cmd.exe`, `msiexec.exe`): hash SHA-256
/// del archivo, catálogo asociado con `CryptCATAdminEnumCatalogFromHash` y
/// verificación con `WTD_CHOICE_CATALOG` (mismos flags offline). Devuelve
/// `Some(código)` si la verificación por catálogo se pudo ejecutar; `None`
/// si no existe catálogo asociado o algo falla (se conserva «sin_firma»).
#[cfg(windows)]
fn codigo_catalogo_offline(ruta: &str) -> Option<i32> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::Cryptography::Catalog::{
        CryptCATAdminAcquireContext2, CryptCATAdminCalcHashFromFileHandle2,
        CryptCATAdminEnumCatalogFromHash, CryptCATAdminReleaseCatalogContext,
        CryptCATAdminReleaseContext, CryptCATCatalogInfoFromContext, CryptCATClose, CryptCATOpen,
        CATALOG_INFO, CRYPTCAT_OPEN_FLAGS, CRYPTCAT_VERSION,
    };
    use windows::Win32::Security::WinTrust::{
        WinVerifyTrust, WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_CATALOG_INFO, WINTRUST_DATA,
        WINTRUST_DATA_0, WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_CATALOG,
        WTD_REVOCATION_CHECK_NONE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY,
        WTD_UI_NONE,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, OPEN_EXISTING,
    };

    let ruta_ancha: Vec<u16> = ruta.encode_utf16().chain(std::iter::once(0)).collect();
    // 1) Contexto de administración de catálogos (hash SHA-256).
    let algoritmo: Vec<u16> = "SHA256".encode_utf16().chain(std::iter::once(0)).collect();
    let mut catadmin: isize = 0;
    if unsafe {
        CryptCATAdminAcquireContext2(&mut catadmin, None, PCWSTR(algoritmo.as_ptr()), None, 0)
    }
    .is_err()
    {
        return None;
    }
    // 2) Handle del archivo con lectura (el cálculo del hash lee el contenido).
    // En windows 0.58 `CreateFileW` devuelve `Result<HANDLE>`: el fallo se
    // trata como «sin catálogo» (se conserva «sin_firma»).
    let hfile = match unsafe {
        CreateFileW(
            PCWSTR(ruta_ancha.as_ptr()),
            GENERIC_READ.0,
            FILE_SHARE_READ,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            HANDLE::default(),
        )
    } {
        Ok(h) => h,
        Err(_) => {
            unsafe {
                let _ = CryptCATAdminReleaseContext(catadmin, 0);
            }
            return None;
        }
    };
    // 3) Hash SHA-256 del archivo (100 % local).
    let mut hash = [0u8; 32];
    let mut cb_hash = 32u32;
    let hash_ok = unsafe {
        CryptCATAdminCalcHashFromFileHandle2(
            catadmin,
            hfile,
            &mut cb_hash,
            Some(hash.as_mut_ptr()),
            0,
        )
    };
    if hash_ok.is_err() || cb_hash == 0 || cb_hash > 32 {
        unsafe {
            let _ = CloseHandle(hfile);
            let _ = CryptCATAdminReleaseContext(catadmin, 0);
        }
        return None;
    }
    // 4) Catálogo asociado a ese hash (0 = no hay catálogo).
    let hcatinfo =
        unsafe { CryptCATAdminEnumCatalogFromHash(catadmin, &hash[..cb_hash as usize], 0, None) };
    if hcatinfo == 0 {
        unsafe {
            let _ = CloseHandle(hfile);
            let _ = CryptCATAdminReleaseContext(catadmin, 0);
        }
        return None;
    }
    // 5) Ruta del catálogo y verificación con WTD_CHOICE_CATALOG (offline).
    let mut catalog_info = CATALOG_INFO {
        cbStruct: std::mem::size_of::<CATALOG_INFO>() as u32,
        wszCatalogFile: [0u16; 260],
    };
    let resultado =
        if unsafe { CryptCATCatalogInfoFromContext(hcatinfo, &mut catalog_info, 0) }.is_ok() {
            let catalogo = unsafe {
                CryptCATOpen(
                    PCWSTR(catalog_info.wszCatalogFile.as_ptr()),
                    CRYPTCAT_OPEN_FLAGS(0),
                    0,
                    CRYPTCAT_VERSION(0),
                    0,
                )
            };
            if catalogo.is_invalid() {
                None
            } else {
                let mut catalogo_datos = WINTRUST_CATALOG_INFO {
                    cbStruct: std::mem::size_of::<WINTRUST_CATALOG_INFO>() as u32,
                    dwCatalogVersion: 0,
                    pcwszCatalogFilePath: PCWSTR(catalog_info.wszCatalogFile.as_ptr()),
                    pcwszMemberTag: PCWSTR::null(),
                    pcwszMemberFilePath: PCWSTR(ruta_ancha.as_ptr()),
                    hMemberFile: HANDLE::default(),
                    // Hash ya calculado en el paso 3: sin recálculo ni red.
                    pbCalculatedFileHash: hash.as_ptr() as *mut u8,
                    cbCalculatedFileHash: cb_hash,
                    pcCatalogContext: std::ptr::null_mut(),
                    // Medido: con hCatAdmin = 0 WinVerifyTrust devuelve
                    // TRUST_E_NOSIGNATURE aunque el catálogo contenga el hash;
                    // con el contexto de administración activo la verificación es
                    // 100 % offline y devuelve 0.
                    hCatAdmin: catadmin,
                };
                let mut datos = WINTRUST_DATA {
                    cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
                    pPolicyCallbackData: std::ptr::null_mut(),
                    pSIPClientData: std::ptr::null_mut(),
                    dwUIChoice: WTD_UI_NONE,
                    fdwRevocationChecks: WTD_REVOKE_NONE,
                    dwUnionChoice: WTD_CHOICE_CATALOG,
                    Anonymous: WINTRUST_DATA_0 {
                        pCatalog: &mut catalogo_datos as *mut WINTRUST_CATALOG_INFO,
                    },
                    dwStateAction: WTD_STATEACTION_VERIFY,
                    hWVTStateData: HANDLE::default(),
                    pwszURLReference: windows::core::PWSTR::null(),
                    dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_REVOCATION_CHECK_NONE,
                    dwUIContext: Default::default(),
                    pSignatureSettings: std::ptr::null_mut(),
                };
                let mut accion = WINTRUST_ACTION_GENERIC_VERIFY_V2;
                // SAFETY: todas las rutas PCWSTR viven en esta pila durante las
                // dos llamadas; `catalogo_datos` también.
                let codigo = unsafe {
                    WinVerifyTrust(
                        None,
                        &mut accion,
                        &mut datos as *mut WINTRUST_DATA as *mut std::ffi::c_void,
                    )
                };
                // CIERRE del estado de WinTrust (siempre, sin fugas).
                datos.dwStateAction = WTD_STATEACTION_CLOSE;
                unsafe {
                    WinVerifyTrust(
                        None,
                        &mut accion,
                        &mut datos as *mut WINTRUST_DATA as *mut std::ffi::c_void,
                    )
                };
                unsafe {
                    let _ = CryptCATClose(catalogo);
                }
                Some(codigo)
            }
        } else {
            None
        };
    unsafe {
        let _ = CloseHandle(hfile);
        if hcatinfo != 0 {
            let _ = CryptCATAdminReleaseCatalogContext(catadmin, hcatinfo, 0);
        }
        let _ = CryptCATAdminReleaseContext(catadmin, 0);
    }
    resultado
}

/// Fuera de Windows no existe WinTrust: toda entrada queda «no verificable».
#[cfg(not(windows))]
pub(crate) fn verificar_firma_archivo(ruta: &str) -> (&'static str, Option<String>) {
    let _ = ruta;
    ("no_verificable", None)
}

/// Nombre del editor (firmante) de la firma incrustada, 100 % offline.
///
/// Receta medida en Windows 11 (auditoría del lote 10): con
/// `CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED[_EMBED]`, `CryptQueryObject` NO
/// rellena `ppvContext` (siempre `null`); rellena `phCryptMsg` y
/// `phCertStore`. Por eso el flujo correcto es:
///   1) `CryptQueryObject` pidiendo `phMsg` + `phCertStore`;
///   2) `CryptMsgGetParam(msg, CMSG_SIGNER_INFO_PARAM, 0, …)` (dos pasadas)
///      para leer `Issuer` y `SerialNumber` del firmante;
///   3) `CertFindCertificateInStore(store, X509|PKCS7, 0,
///      CERT_FIND_SUBJECT_CERT, &cert_info, None)` con un `CERT_INFO` que
///      lleva el `SerialNumber` del firmante y `Subject` = bytes DER del
///      `Issuer` (medido: devuelve el certificado del firmante real);
///   4) `CertGetNameStringW(cert, CERT_NAME_SIMPLE_DISPLAY_TYPE, …)` para el
///      nombre legible (p. ej. «Microsoft Corporation»).
///
/// `None` si no hay firma incrustada (firma de catálogo pura — `cmd.exe` y
/// `msiexec.exe` fallan aquí y eso es correcto), si el nombre no puede
/// leerse o ante cualquier fallo: nunca lanza. Libera SIEMPRE el contexto
/// de certificado, `CryptMsgClose(msg)` y `CertCloseStore(store, 0)`, solo
/// cuando los handles no sean nulos/inválidos.
#[cfg(windows)]
fn editor_de_firma(ruta: &str) -> Option<String> {
    use windows::Win32::Security::Cryptography::{
        CertCloseStore, CertFindCertificateInStore, CertFreeCertificateContext, CertGetNameStringW,
        CryptMsgClose, CryptMsgGetParam, CryptQueryObject, CERT_CONTEXT, CERT_FIND_SUBJECT_CERT,
        CERT_INFO, CERT_NAME_SIMPLE_DISPLAY_TYPE, CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED,
        CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED, CERT_QUERY_CONTENT_TYPE_FLAGS,
        CERT_QUERY_FORMAT_FLAG_BINARY, CERT_QUERY_OBJECT_FILE, CMSG_SIGNER_INFO,
        CMSG_SIGNER_INFO_PARAM, CRYPT_INTEGER_BLOB, HCERTSTORE, PKCS_7_ASN_ENCODING,
        X509_ASN_ENCODING,
    };

    let ruta_ancha: Vec<u16> = ruta.encode_utf16().chain(std::iter::once(0)).collect();
    let mut store = HCERTSTORE::default();
    let mut msg: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut contexto: *mut std::ffi::c_void = std::ptr::null_mut();
    // SAFETY: PCWSTR terminado en NUL; `store`, `msg` y `contexto` son salidas
    // válidas. Solo contenido/formato binario esperados: sin consultas de red.
    let consulta = unsafe {
        CryptQueryObject(
            CERT_QUERY_OBJECT_FILE,
            ruta_ancha.as_ptr() as *const std::ffi::c_void,
            // PKCS7_SIGNED (0x100) | PKCS7_SIGNED_EMBED (0x400): 0.58 no
            // implementa BitOr sobre estos flags, se compone el valor.
            CERT_QUERY_CONTENT_TYPE_FLAGS(
                CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED.0
                    | CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED.0,
            ),
            CERT_QUERY_FORMAT_FLAG_BINARY,
            0,
            None,
            None,
            None,
            Some(&mut store),
            Some(&mut msg),
            Some(&mut contexto),
        )
    };
    // Sin firma incrustada (firma de catálogo pura): CryptQueryObject falla o
    // no hay mensaje; el editor queda None sin error.
    if consulta.is_err() || msg.is_null() {
        unsafe {
            if !contexto.is_null() {
                let _ = CertFreeCertificateContext(Some(contexto as *const CERT_CONTEXT));
            }
            let _ = CertCloseStore(store, 0);
        }
        return None;
    }
    let resultado = (|| unsafe {
        // 2) CMSG_SIGNER_INFO del firmante (dos pasadas: tamaño y datos).
        let mut largo: u32 = 0;
        if CryptMsgGetParam(msg, CMSG_SIGNER_INFO_PARAM, 0, None, &mut largo).is_err() || largo == 0
        {
            return None;
        }
        let mut buffer = vec![0u8; largo as usize];
        if CryptMsgGetParam(
            msg,
            CMSG_SIGNER_INFO_PARAM,
            0,
            Some(buffer.as_mut_ptr() as *mut std::ffi::c_void),
            &mut largo,
        )
        .is_err()
        {
            return None;
        }
        let signer = buffer.as_ptr() as *const CMSG_SIGNER_INFO;
        // 3) Certificado del firmante en el store del mensaje: SerialNumber
        //    del firmante + Subject con los bytes DER del Issuer.
        let cert_info = CERT_INFO {
            dwVersion: 0,
            SerialNumber: CRYPT_INTEGER_BLOB {
                cbData: (*signer).SerialNumber.cbData,
                pbData: (*signer).SerialNumber.pbData,
            },
            SignatureAlgorithm: Default::default(),
            Issuer: CRYPT_INTEGER_BLOB {
                cbData: (*signer).Issuer.cbData,
                pbData: (*signer).Issuer.pbData,
            },
            NotBefore: Default::default(),
            NotAfter: Default::default(),
            Subject: CRYPT_INTEGER_BLOB {
                cbData: (*signer).Issuer.cbData,
                pbData: (*signer).Issuer.pbData,
            },
            SubjectPublicKeyInfo: Default::default(),
            IssuerUniqueId: Default::default(),
            SubjectUniqueId: Default::default(),
            cExtension: 0,
            rgExtension: std::ptr::null_mut(),
        };
        let found = CertFindCertificateInStore(
            store,
            X509_ASN_ENCODING | PKCS_7_ASN_ENCODING,
            0,
            CERT_FIND_SUBJECT_CERT,
            Some(&cert_info as *const CERT_INFO as *const std::ffi::c_void),
            None,
        );
        if found.is_null() {
            return None;
        }
        // 4) Nombre legible del firmante (dos pasadas; el largo incluye NUL).
        let nombre = (|| {
            let largo = CertGetNameStringW(found, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, None);
            if largo == 0 {
                return None;
            }
            let mut buffer = vec![0u16; largo as usize];
            let escritos = CertGetNameStringW(
                found,
                CERT_NAME_SIMPLE_DISPLAY_TYPE,
                0,
                None,
                Some(&mut buffer),
            );
            if escritos == 0 {
                return None;
            }
            let fin = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
            let nombre = String::from_utf16_lossy(&buffer[..fin]).trim().to_string();
            if nombre.is_empty() {
                None
            } else {
                Some(nombre)
            }
        })();
        let _ = CertFreeCertificateContext(Some(found));
        nombre
    })();
    // Liberación SIEMPRE de los tres recursos (solo si son válidos): sin fugas.
    unsafe {
        if !contexto.is_null() {
            let _ = CertFreeCertificateContext(Some(contexto as *const CERT_CONTEXT));
        }
        if !msg.is_null() {
            let _ = CryptMsgClose(Some(msg));
        }
        let _ = CertCloseStore(store, 0);
    }
    resultado
}

/// Añade `firma` y `firma_editor` a cada entrada del inicio. La ruta
/// candidata: en entradas «carpeta» con `destino` no vacío se usa `destino`;
/// si no, `extraer_ejecutable(comando)`. Caché local por ruta en minúsculas
/// (el mismo binario repetido se verifica una sola vez).
fn anotar_firmas(entradas: &mut [Value]) {
    let mut cache: std::collections::HashMap<String, (&'static str, Option<String>)> =
        std::collections::HashMap::new();
    for e in entradas.iter_mut() {
        let origen = e.get("origen").and_then(Value::as_str).unwrap_or("");
        let destino = e.get("destino").and_then(Value::as_str).unwrap_or("");
        let comando = e.get("comando").and_then(Value::as_str).unwrap_or("");
        let candidato: Option<String> = if origen == "carpeta" && !destino.is_empty() {
            Some(destino.to_string())
        } else {
            extraer_ejecutable(comando)
        };
        let (estado, editor) = match candidato {
            None => ("no_verificable", None),
            Some(ruta) => {
                let clave = ruta.to_lowercase();
                if let Some(cacheado) = cache.get(&clave) {
                    (cacheado.0, cacheado.1.clone())
                } else {
                    let valor = verificar_firma_archivo(&ruta);
                    cache.insert(clave, (valor.0, valor.1.clone()));
                    valor
                }
            }
        };
        e["firma"] = json!(estado);
        e["firma_editor"] = match editor {
            Some(editor) => json!(editor),
            None => Value::Null,
        };
    }
}

/// Lista combinada de TODO el inicio automático de Windows (activas de las
/// tres fuentes + deshabilitadas del respaldo JSON; las tareas NO se
/// duplican desde el respaldo: la lista en vivo ya refleja su estado real).
pub(crate) fn listar_inicios() -> Vec<Value> {
    let mut activas = listar_inicios_registro();
    activas.extend(listar_inicios_carpeta());
    activas.extend(listar_tareas_logon());
    let mut deshabilitadas = Vec::new();
    for e in leer_respaldo_inicio() {
        let origen = e
            .get("origen")
            .and_then(Value::as_str)
            .unwrap_or("registro");
        if origen == "tarea" {
            continue; // la lista en vivo de tareas ya la cubre
        }
        let mut base = json!({
            "id": e.get("id").and_then(Value::as_str).unwrap_or(""),
            "nombre": e.get("nombre").and_then(Value::as_str).unwrap_or(""),
            "comando": e.get("comando").and_then(Value::as_str).unwrap_or(""),
            "origen": origen,
            "estado": "deshabilitado",
            "fecha": e.get("fecha").and_then(Value::as_str).unwrap_or(""),
        });
        if origen == "carpeta" {
            let ambito = e.get("ambito").and_then(Value::as_str).unwrap_or("Usuario");
            base["ambito"] = json!(ambito);
            base["requiere_admin"] = json!(e
                .get("requiere_admin")
                .and_then(Value::as_bool)
                .unwrap_or(ambito == "Sistema"));
            base["ruta"] = json!(e.get("ruta").and_then(Value::as_str).unwrap_or(""));
            base["archivo"] = json!(e.get("archivo").and_then(Value::as_str).unwrap_or(""));
            base["destino"] = json!(e.get("destino").and_then(Value::as_str).unwrap_or(""));
        } else {
            // «registro»: también respaldos antiguos sin campo `origen`.
            let colmena = e.get("colmena").and_then(Value::as_str).unwrap_or("HKCU");
            base["colmena"] = json!(colmena);
            base["subclave"] = json!(e.get("subclave").and_then(Value::as_str).unwrap_or(""));
            base["tipo"] = json!(e.get("tipo").and_then(Value::as_str).unwrap_or("REG_SZ"));
            base["ambito"] = json!(if colmena == "HKLM" {
                "Sistema"
            } else {
                "Usuario"
            });
            base["requiere_admin"] = json!(e
                .get("requiere_admin")
                .and_then(Value::as_bool)
                .unwrap_or(colmena == "HKLM"));
        }
        deshabilitadas.push(base);
    }
    activas.extend(deshabilitadas);
    // v2.2 lote 10: estado de la firma Authenticode de cada ejecutable
    // (100 % offline, con caché por ruta).
    anotar_firmas(&mut activas);
    activas
}

/// Localiza una entrada activa por id exacto o por nombre+ámbito.
fn buscar_entrada_activa<'a>(
    entradas: &'a [Value],
    id_entrada: &str,
    nombre: &str,
    ambito: &str,
) -> Option<&'a Value> {
    if !id_entrada.is_empty() {
        for e in entradas {
            if e.get("id").and_then(Value::as_str) == Some(id_entrada) {
                return Some(e);
            }
        }
    }
    if !nombre.is_empty() {
        for e in entradas {
            if e.get("nombre").and_then(Value::as_str) == Some(nombre)
                && (ambito.is_empty()
                    || e.get("ambito")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_lowercase()
                        == ambito.to_lowercase())
            {
                return Some(e);
            }
        }
    }
    None
}

/// Entradas activas de la fuente pedida (todas si `origen` está vacío).
fn activas_por_origen(origen: &str) -> Vec<Value> {
    match origen {
        "registro" => listar_inicios_registro(),
        "carpeta" => listar_inicios_carpeta(),
        "tarea" => listar_tareas_logon(),
        _ => {
            let mut todas = listar_inicios_registro();
            todas.extend(listar_inicios_carpeta());
            todas.extend(listar_tareas_logon());
            todas
        }
    }
}

/// Ámbito de una entrada del respaldo JSON (las antiguas sin `origen` derivan
/// de su colmena: HKLM -> «Sistema»).
fn ambito_respaldo(e: &Value) -> String {
    let origen = e
        .get("origen")
        .and_then(Value::as_str)
        .unwrap_or("registro");
    if origen == "registro" {
        let colmena = e
            .get("colmena")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_uppercase();
        return if colmena == "HKLM" {
            "Sistema".to_string()
        } else {
            "Usuario".to_string()
        };
    }
    e.get("ambito")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// Identificador legible de la entrada (para el log de auditoría).
fn resumen_entrada(e: &Value) -> String {
    let origen = e
        .get("origen")
        .and_then(Value::as_str)
        .unwrap_or("registro");
    match origen {
        "carpeta" => e
            .get("ruta")
            .or_else(|| e.get("nombre"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        "tarea" => format!(
            "{}{}",
            e.get("task_path").and_then(Value::as_str).unwrap_or("\\"),
            e.get("task_name")
                .or_else(|| e.get("nombre"))
                .and_then(Value::as_str)
                .unwrap_or("")
        ),
        _ => format!(
            "{}\\{}",
            e.get("colmena").and_then(Value::as_str).unwrap_or("HKCU"),
            e.get("nombre").and_then(Value::as_str).unwrap_or("")
        ),
    }
}

/// Localiza una entrada en el respaldo JSON: por id exacto o nombre+ámbito.
/// Si `origen` se indica, la búsqueda por nombre se limita a esa fuente.
fn buscar_en_respaldo<'a>(
    respaldo: &'a [Value],
    id_entrada: &str,
    nombre: &str,
    ambito: &str,
    origen: &str,
) -> Option<&'a Value> {
    if !id_entrada.is_empty() {
        for e in respaldo {
            if e.get("id").and_then(Value::as_str) == Some(id_entrada) {
                return Some(e);
            }
        }
    }
    if !nombre.is_empty() {
        let ambito_l = ambito.to_lowercase();
        for e in respaldo {
            if !origen.is_empty()
                && e.get("origen")
                    .and_then(Value::as_str)
                    .unwrap_or("registro")
                    != origen
            {
                continue;
            }
            if e.get("nombre").and_then(Value::as_str) != Some(nombre) {
                continue;
            }
            if ambito_l.is_empty() || ambito_respaldo(e).to_lowercase() == ambito_l {
                return Some(e);
            }
        }
    }
    None
}

/// Sufijo del mensaje de éxito al deshabilitar, según la fuente y el idioma
/// de la UI (lote v2.2 ítem 9: el aviso verde se traducían solo al ES).
fn mensaje_deshabilitado(origen: &str, en: bool) -> &'static str {
    if en {
        return match origen {
            "registro" => "disabled (backup saved in dstforge_startup_backup.json)",
            "carpeta" => {
                "disabled (file moved to startup_disabled/ and backed up in dstforge_startup_backup.json)"
            }
            "tarea" => {
                "disabled (change recorded in dstforge_startup_backup.json; reversible with \"Enable\")"
            }
            _ => "disabled (recorded in dstforge_startup_backup.json)",
        };
    }
    match origen {
        "registro" => "deshabilitada (respaldo guardado en dstforge_startup_backup.json)",
        "carpeta" => {
            "deshabilitada (archivo movido a startup_disabled/ y respaldado en dstforge_startup_backup.json)"
        }
        "tarea" => {
            "deshabilitada (cambio registrado en dstforge_startup_backup.json; reversible con «Habilitar»)"
        }
        _ => "deshabilitada (registrada en dstforge_startup_backup.json)",
    }
}

/// Mueve un archivo: atómico si están en el mismo volumen; si no, copia+baja.
fn mover_archivo(desde: &std::path::Path, hacia: &std::path::Path) -> std::io::Result<()> {
    match std::fs::rename(desde, hacia) {
        Ok(_) => Ok(()),
        Err(e) => {
            std::fs::copy(desde, hacia)?;
            std::fs::remove_file(desde)?;
            let _ = e;
            Ok(())
        }
    }
}

/// Elimina el valor de su clave Run de forma nativa (`crate::win_reg`).
/// Devuelve (ok, detalle). Nunca lanza: los fallos de permiso se reportan con
/// el mensaje exacto.
fn deshabilitar_valor_registro(entrada: &Value) -> (bool, String) {
    let colmena = entrada
        .get("colmena")
        .and_then(Value::as_str)
        .unwrap_or("HKCU");
    let subclave = entrada
        .get("subclave")
        .and_then(Value::as_str)
        .unwrap_or("");
    let nombre = entrada.get("nombre").and_then(Value::as_str).unwrap_or("");
    if subclave.is_empty() {
        return (
            false,
            format!("No se pudo abrir la clave de Registro {colmena}\\{subclave}"),
        );
    }
    let (ok, err) = crate::win_reg::borrar_valor(colmena, subclave, nombre);
    if ok {
        return (true, String::new());
    }
    if crate::win_reg::es_error_permiso(&err) {
        return (
            false,
            "Permiso denegado: se requieren privilegios de administrador para deshabilitar entradas del ámbito «Sistema» (HKLM)".to_string(),
        );
    }
    (false, format!("No se pudo eliminar la entrada: {err}"))
}

/// Deshabilita/habilita una tarea programada (Disable/Enable-ScheduledTask
/// con respaldo `schtasks`). Devuelve (ok, detalle). Nunca lanza.
fn cambiar_estado_tarea(
    ruta_tarea: &str,
    nombre_tarea: &str,
    deshabilitar: bool,
) -> (bool, String) {
    let cmdlet = if deshabilitar {
        "Disable-ScheduledTask"
    } else {
        "Enable-ScheduledTask"
    };
    let script = format!(
        "$ErrorActionPreference='Stop';{cmdlet} -TaskPath '{}' -TaskName '{}' -ErrorAction Stop | Out-Null",
        escapa_ps(ruta_tarea),
        escapa_ps(nombre_tarea)
    );
    let (rc, out, err) = ps_script(&script, Duration::from_secs(60));
    if rc == 0 {
        return (true, String::new());
    }
    // Respaldo: schtasks (por si PowerShell o el módulo no están disponibles).
    let tp = ruta_tarea.trim_end_matches('\\');
    let tn_completa = format!("{tp}\\{nombre_tarea}");
    let flag = if deshabilitar { "/DISABLE" } else { "/ENABLE" };
    let (rc2, out2, err2) = crate::red::ejecutar_proceso_publico(
        "schtasks",
        &["/Change", "/TN", &tn_completa, flag],
        Duration::from_secs(60),
    );
    if rc2 == 0 {
        return (true, String::new());
    }
    let detalle = [
        err.trim().to_string(),
        out.trim().to_string(),
        err2.trim().to_string(),
        out2.trim().to_string(),
    ]
    .into_iter()
    .find(|s| !s.is_empty())
    .unwrap_or_else(|| format!("PowerShell y schtasks fallaron (código {rc2})"));
    let detalle: String = detalle.chars().take(300).collect();
    (false, detalle)
}

/// Mueve el archivo de la carpeta de inicio a startup_disabled/. El llamador
/// ya escribió el respaldo JSON (con `ruta` y `destino` exactos) antes de
/// invocar esta función, de modo que el movimiento siempre es reversible.
fn deshabilitar_archivo_inicio(copia: &Value) -> (bool, String) {
    let ruta = copia.get("ruta").and_then(Value::as_str).unwrap_or("");
    if ruta.is_empty() || !std::path::Path::new(ruta).is_file() {
        return (
            false,
            "El archivo ya no existe en la carpeta de inicio".to_string(),
        );
    }
    let destino = copia.get("destino").and_then(Value::as_str).unwrap_or("");
    if destino.is_empty() {
        return (
            false,
            "El respaldo no indica destino en startup_disabled/".to_string(),
        );
    }
    if let Some(padre) = std::path::Path::new(destino).parent() {
        if let Err(e) = std::fs::create_dir_all(padre) {
            return (false, format!("No se pudo crear startup_disabled/: {e}"));
        }
    }
    match mover_archivo(std::path::Path::new(ruta), std::path::Path::new(destino)) {
        Ok(_) => (true, String::new()),
        Err(e) => (
            false,
            format!("No se pudo mover el archivo a startup_disabled/: {e}"),
        ),
    }
}

/// Deshabilita o habilita una entrada de inicio con respaldo reversible.
/// Cubre las tres fuentes del inicio de Windows (`origen`). En todos los
/// casos el respaldo se escribe ANTES de tocar el sistema: si falla su
/// escritura, no se modifica nada. Devuelve (ok, mensaje). Nunca lanza.
pub fn toggle_inicio(
    accion: &str,
    id_entrada: &str,
    nombre: &str,
    ambito: &str,
    origen: &str,
) -> (bool, String) {
    if accion != "deshabilitar" && accion != "habilitar" {
        return (false, format!("Acción no válida: {accion}"));
    }
    if id_entrada.is_empty() && nombre.is_empty() {
        return (false, "Falta el id o el nombre de la entrada".to_string());
    }
    let origen = if matches!(origen, "registro" | "carpeta" | "tarea") {
        origen
    } else {
        ""
    };

    let mut respaldo = leer_respaldo_inicio();

    if accion == "deshabilitar" {
        let activas = activas_por_origen(origen);
        let Some(entrada) = buscar_entrada_activa(&activas, id_entrada, nombre, ambito) else {
            return (
                false,
                "Entrada no encontrada (claves Run del Registro, carpetas de inicio ni tareas «Al iniciar sesión»)"
                    .to_string(),
            );
        };
        let mut copia = entrada.clone();
        if copia.get("origen").and_then(Value::as_str) == Some("tarea")
            && copia.get("estado").and_then(Value::as_str) != Some("activo")
        {
            let nombre_t = copia.get("nombre").and_then(Value::as_str).unwrap_or("");
            return (true, format!("La tarea «{nombre_t}» ya está deshabilitada"));
        }
        let fecha = api_common::marca_local();
        copia["fecha"] = json!(fecha);
        let origen_ejec = copia
            .get("origen")
            .and_then(Value::as_str)
            .unwrap_or("registro")
            .to_string();
        let id_copia = copia
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if origen_ejec == "carpeta" {
            // Destino exacto dentro de startup_disabled/ (con el id delante
            // para que archivos con el mismo nombre no colisionen).
            let archivo = copia
                .get("archivo")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .unwrap_or_else(|| {
                    std::path::Path::new(copia.get("ruta").and_then(Value::as_str).unwrap_or(""))
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default()
                });
            let id_pref = if id_copia.is_empty() {
                "inicio"
            } else {
                &id_copia
            };
            let destino =
                config::ruta_carpeta_startup_disabled().join(format!("{id_pref}_{archivo}"));
            copia["destino"] = json!(destino.to_string_lossy());
        }
        // 1) Respaldo primero: si falla la escritura, NO se toca nada.
        respaldo.retain(|e| e.get("id").and_then(Value::as_str) != Some(id_copia.as_str()));
        respaldo.push(copia.clone());
        if !guardar_respaldo_inicio(&respaldo) {
            return (
                false,
                "No se pudo escribir el respaldo (dstforge_startup_backup.json); no se modificó nada"
                    .to_string(),
            );
        }
        // 2) Solo ahora se deshabilita la entrada en su fuente real.
        let (ok, detalle) = match origen_ejec.as_str() {
            "carpeta" => deshabilitar_archivo_inicio(&copia),
            "tarea" => cambiar_estado_tarea(
                copia
                    .get("task_path")
                    .and_then(Value::as_str)
                    .unwrap_or("\\"),
                copia
                    .get("task_name")
                    .or_else(|| copia.get("nombre"))
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                true,
            ),
            _ => deshabilitar_valor_registro(entrada),
        };
        if !ok {
            // Revertir el respaldo para no dejar entradas fantasma.
            respaldo.retain(|e| e.get("id").and_then(Value::as_str) != Some(id_copia.as_str()));
            guardar_respaldo_inicio(&respaldo);
            let mensaje = if detalle.is_empty() {
                "No se pudo deshabilitar la entrada".to_string()
            } else {
                detalle
            };
            return (false, mensaje);
        }
        api_common::escribir_log(&[
            format!("=== Sistema {fecha} — Inicio ==="),
            format!(
                "[{fecha}] DESHABILITADO ({origen_ejec}) | {} | {}",
                resumen_entrada(&copia),
                copia
                    .get("comando")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .chars()
                    .take(180)
                    .collect::<String>()
            ),
        ]);
        let nombre_c = copia.get("nombre").and_then(Value::as_str).unwrap_or("");
        let en = matches!(
            crate::ui_prefs::cargar().idioma,
            crate::ui_prefs::Idioma::En
        );
        return (
            true,
            format!("«{nombre_c}» {}", mensaje_deshabilitado(&origen_ejec, en)),
        );
    }

    // accion == "habilitar": restaurar desde el respaldo (o reactivar tarea).
    let copia = buscar_en_respaldo(&respaldo, id_entrada, nombre, ambito, origen);
    let origen_resp = copia
        .and_then(|e| e.get("origen"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    if origen_resp == "tarea" || (origen == "tarea" && copia.is_none()) {
        // Habilitar la tarea. El registro del respaldo es OPCIONAL: la tarea
        // puede haberse deshabilitado desde el exterior.
        let mut ruta_tarea = copia
            .and_then(|e| e.get("task_path"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut nombre_tarea = copia
            .and_then(|e| e.get("task_name"))
            .or_else(|| copia.and_then(|e| e.get("nombre")))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if nombre_tarea.is_empty() {
            for t in listar_tareas_logon() {
                let coincide_id = !id_entrada.is_empty()
                    && t.get("id").and_then(Value::as_str) == Some(id_entrada);
                let coincide_nombre = !nombre.is_empty()
                    && t.get("nombre").and_then(Value::as_str) == Some(nombre)
                    && (ambito.is_empty()
                        || t.get("ambito")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_lowercase()
                            == ambito.to_lowercase());
                if coincide_id || coincide_nombre {
                    ruta_tarea = t
                        .get("task_path")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    nombre_tarea = t
                        .get("nombre")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    break;
                }
            }
        }
        if nombre_tarea.is_empty() {
            return (
                false,
                "Tarea no encontrada (ni en el respaldo ni en el Programador de tareas)"
                    .to_string(),
            );
        }
        let (ok, detalle) = cambiar_estado_tarea(&ruta_tarea, &nombre_tarea, false);
        if !ok {
            let mensaje = if detalle.is_empty() {
                "No se pudo habilitar la tarea".to_string()
            } else {
                detalle
            };
            return (false, mensaje);
        }
        let comando_copia = copia
            .and_then(|e| e.get("comando"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .chars()
            .take(180)
            .collect::<String>();
        if let Some(c) = copia {
            let id_c = c
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            respaldo.retain(|e| e.get("id").and_then(Value::as_str) != Some(id_c.as_str()));
            guardar_respaldo_inicio(&respaldo);
        }
        let marca = api_common::marca_local();
        api_common::escribir_log(&[
            format!("=== Sistema {marca} — Inicio ==="),
            format!("[{marca}] HABILITADO (tarea) | {ruta_tarea}{nombre_tarea} | {comando_copia}"),
        ]);
        return (true, format!("«{nombre_tarea}» habilitada de nuevo"));
    }

    let Some(copia) = copia else {
        return (
            false,
            "Entrada no encontrada en el respaldo (no está deshabilitada)".to_string(),
        );
    };

    if origen_resp == "carpeta" {
        let destino = copia
            .get("destino")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let ruta_original = copia
            .get("ruta")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if destino.is_empty() || !std::path::Path::new(&destino).is_file() {
            return (
                false,
                "No se encontró el archivo guardado en startup_disabled/ (¿se movió o se borró?)"
                    .to_string(),
            );
        }
        if ruta_original.is_empty() {
            return (false, "El respaldo no indica la ruta original".to_string());
        }
        if std::path::Path::new(&ruta_original).exists() {
            return (
                false,
                format!(
                    "Ya existe un archivo con el mismo nombre en la ruta original ({ruta_original}); muévelo o renómbralo antes de habilitar"
                ),
            );
        }
        if let Some(padre) = std::path::Path::new(&ruta_original).parent() {
            let _ = std::fs::create_dir_all(padre);
        }
        if let Err(e) = mover_archivo(
            std::path::Path::new(&destino),
            std::path::Path::new(&ruta_original),
        ) {
            return (
                false,
                format!("No se pudo restaurar el archivo a la carpeta de inicio: {e}"),
            );
        }
        // Solo se quita del respaldo si la restauración fue exitosa.
        let id_c = copia
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let comando_copia: String = copia
            .get("comando")
            .and_then(Value::as_str)
            .unwrap_or("")
            .chars()
            .take(180)
            .collect();
        let nombre_copia = copia
            .get("nombre")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        respaldo.retain(|e| e.get("id").and_then(Value::as_str) != Some(id_c.as_str()));
        guardar_respaldo_inicio(&respaldo);
        let marca = api_common::marca_local();
        api_common::escribir_log(&[
            format!("=== Sistema {marca} — Inicio ==="),
            format!("[{marca}] HABILITADO (carpeta) | {ruta_original} | {comando_copia}"),
        ]);
        return (
            true,
            format!(
                "«{nombre_copia}» habilitada de nuevo (archivo restaurado a su carpeta de inicio)"
            ),
        );
    }

    // origen_resp == "registro": restaurar el valor exacto (flujo histórico).
    let colmena = copia
        .get("colmena")
        .and_then(Value::as_str)
        .unwrap_or("HKCU")
        .to_string();
    let subclave = copia
        .get("subclave")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let nombre_val = copia
        .get("nombre")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let comando = copia
        .get("comando")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let tipo_reg = match copia.get("tipo").and_then(Value::as_str).unwrap_or("") {
        "REG_EXPAND_SZ" => "REG_EXPAND_SZ",
        _ => "REG_SZ", // REG_SZ y cualquier otro: REG_SZ (flujo histórico)
    };
    if subclave.is_empty() {
        return (
            false,
            format!("No se pudo abrir la clave de Registro {colmena}\\{subclave}"),
        );
    }
    let (ok, err) = crate::win_reg::escribir_valor(
        &colmena,
        &subclave,
        &nombre_val,
        tipo_reg,
        &Value::String(comando.clone()),
    );
    if !ok {
        if crate::win_reg::es_error_permiso(&err) {
            return (
                false,
                "Permiso denegado: se requieren privilegios de administrador para habilitar entradas del ámbito «Sistema» (HKLM)"
                    .to_string(),
            );
        }
        return (false, format!("No se pudo restaurar la entrada: {err}"));
    }

    // Solo se quita del respaldo si la restauración en el Registro fue exitosa.
    let id_c = copia
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    respaldo.retain(|e| e.get("id").and_then(Value::as_str) != Some(id_c.as_str()));
    guardar_respaldo_inicio(&respaldo);
    let marca = api_common::marca_local();
    api_common::escribir_log(&[
        format!("=== Sistema {marca} — Inicio ==="),
        format!(
            "[{marca}] HABILITADO | {colmena}\\{nombre_val} | {}",
            comando.chars().take(180).collect::<String>()
        ),
    ]);
    (true, format!("«{nombre_val}» habilitada de nuevo"))
}

// ---------------------------------------------------------------------------
// 2) Mantenimiento del sistema asíncrono (SFC, DISM y WinSxS)
// ---------------------------------------------------------------------------

/// Catálogo cerrado de acciones permitidas (sin aceptar comandos
/// arbitrarios): (clave, argv exacto, etiqueta legible).
const MANTENIMIENTO_ACCIONES: [(&str, &[&str], &str); 5] = [
    (
        "sfc",
        &["sfc", "/scannow"],
        "Comprobación de archivos del sistema (SFC /scannow)",
    ),
    (
        "dism_check",
        &["DISM", "/Online", "/Cleanup-Image", "/CheckHealth"],
        "DISM: comprobar salud de la imagen (CheckHealth)",
    ),
    (
        "dism_scan",
        &["DISM", "/Online", "/Cleanup-Image", "/ScanHealth"],
        "DISM: explorar salud de la imagen (ScanHealth)",
    ),
    (
        "dism_restore",
        &["DISM", "/Online", "/Cleanup-Image", "/RestoreHealth"],
        "DISM: reparar imagen del sistema (RestoreHealth)",
    ),
    (
        "winsxs",
        &[
            "DISM",
            "/Online",
            "/Cleanup-Image",
            "/StartComponentCleanup",
        ],
        "DISM: limpieza de componentes obsoletos de Windows (WinSxS)",
    ),
];

/// Claves del catálogo ordenadas (las devuelve GET /mantenimiento/estado).
fn acciones_mantenimiento_ordenadas() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = MANTENIMIENTO_ACCIONES.iter().map(|a| a.0).collect();
    v.sort_unstable();
    v
}

/// Estado global de la tarea de mantenimiento (lo consulta el endpoint).
#[derive(Clone, Default)]
struct EstadoMantenimiento {
    activo: bool,
    accion: Option<String>,
    etiqueta: String,
    inicio: Option<f64>,
    fin: Option<f64>,
    duracion_s: Option<f64>,
    codigo: Option<i32>,
    ok: Option<bool>,
    salida: String,
    error: Option<String>,
}

impl EstadoMantenimiento {
    fn a_json(&self) -> Value {
        json!({
            "activo": self.activo,
            "accion": self.accion,
            "etiqueta": self.etiqueta,
            "inicio": self.inicio,
            "fin": self.fin,
            "duracion_s": self.duracion_s,
            "codigo": self.codigo,
            "ok": self.ok,
            "salida": self.salida,
            "error": self.error,
        })
    }
}

static MANT_LOCK: Mutex<()> = Mutex::new(());
static MANT_ESTADO: Mutex<EstadoMantenimiento> = Mutex::new(EstadoMantenimiento {
    activo: false,
    accion: None,
    etiqueta: String::new(),
    inicio: None,
    fin: None,
    duracion_s: None,
    codigo: None,
    ok: None,
    salida: String::new(),
    error: None,
});

fn mant_estado() -> &'static Mutex<EstadoMantenimiento> {
    // Mutex::const_new es estable desde Rust 1.63; el static ya garantiza la
    // inicialización única.
    &MANT_ESTADO
}

/// MEN-01: reserva el hueco de mantenimiento de forma ATÓMICA respecto a
/// otras tareas. Toma `MANT_LOCK` (serialización externa) y, ya dentro,
/// comprueba `MANT_ESTADO.activo` y escribe el estado inicial, de modo que
/// la comprobación y la transición a `activo = true` ocurren con la misma
/// llave tomada: dos peticiones concurrentes no pueden pasar ambas el
/// filtro de «ocupado» ni arrancar dos tareas en paralelo.
///
/// Devuelve `Ok(())` si quedó reservada, o `Err(etiqueta)` con la tarea que
/// ya estaba en curso.
fn reservar_mantenimiento(accion: &str, etiqueta: &str) -> Result<(), String> {
    let _lock = MANT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut g = mant_estado().lock().unwrap_or_else(|e| e.into_inner());
    if g.activo {
        return Err(if g.etiqueta.is_empty() {
            g.accion.clone().unwrap_or_default()
        } else {
            g.etiqueta.clone()
        });
    }
    *g = EstadoMantenimiento {
        activo: true,
        accion: Some(accion.to_string()),
        etiqueta: etiqueta.to_string(),
        inicio: Some(ahora_epoch()),
        fin: None,
        duracion_s: None,
        codigo: None,
        ok: None,
        salida: String::new(),
        error: None,
    };
    Ok(())
}

/// LIBERA el hueco reservado por `reservar_mantenimiento` cuando el hilo no
/// llega a ejecutarse (fallo de spawn): sin esto la UI quedaría «ocupada»
/// de forma permanente.
fn liberar_mantenimiento() {
    let _lock = MANT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut g = mant_estado().lock().unwrap_or_else(|e| e.into_inner());
    if g.activo {
        *g = EstadoMantenimiento::default();
    }
}

/// v2.1 (I11): porcentaje de un tick de la barra de progreso de DISM
/// («[=====…64.3%…    ]»). None si la línea no es un tick de progreso.
fn pct_de_tick_progreso(linea: &str) -> Option<f64> {
    let s = linea.trim();
    if !s.contains('%') || !(s.contains('=') || s.starts_with('[')) {
        return None;
    }
    let idx = s.find('%')?;
    let bytes = s.as_bytes();
    let mut start = idx;
    while start > 0 && (bytes[start - 1].is_ascii_digit() || bytes[start - 1] == b'.') {
        start -= 1;
    }
    if start == idx {
        return None;
    }
    s[start..idx].trim().parse::<f64>().ok()
}

/// v2.1 (I11): versión del volcado de DISM/SFC para el LOG: en vez de cada
/// tick \r de la barra de progreso, se conserva solo el primer tick de cada
/// hito (10/50/90/100 %) y el resto de líneas con contenido. La UI sigue
/// recibiendo la salida completa; solo se acota dstforge_log.txt.
fn log_hitos_progreso(texto: &str) -> String {
    const HITOS: [f64; 4] = [10.0, 50.0, 90.0, 100.0];
    let mut lineas: Vec<String> = Vec::new();
    let mut cumplidos = [false; HITOS.len()];
    for chunk in texto.split(['\r', '\n']) {
        let t = chunk.trim();
        if t.is_empty() {
            continue;
        }
        if let Some(pct) = pct_de_tick_progreso(t) {
            for (i, h) in HITOS.iter().enumerate() {
                if pct >= *h && !cumplidos[i] {
                    cumplidos[i] = true;
                    lineas.push(format!("PROGRESO | {pct:.1}% (hito {h:.0}%)"));
                }
            }
            continue;
        }
        lineas.push(t.to_string());
    }
    lineas.join("\n")
}

/// Copia del estado actual con la duración transcurrida (si está activo).
pub fn estado_mantenimiento() -> Value {
    let estado = {
        let g = mant_estado().lock().unwrap_or_else(|e| e.into_inner());
        g.a_json()
    };
    let mut salida = json!({});
    let activo = estado
        .get("activo")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let inicio = estado.get("inicio").and_then(Value::as_f64);
    if let (true, Some(ini)) = (activo, inicio) {
        salida["transcurrida_s"] = json!(redondear_1(ahora_epoch() - ini));
    } else {
        salida["transcurrida_s"] = estado.get("duracion_s").cloned().unwrap_or(Value::Null);
    }
    let Some(obj) = estado.as_object() else {
        return estado;
    };
    let mut completo = serde_json::Map::new();
    for (k, v) in obj {
        completo.insert(k.clone(), v.clone());
    }
    for (k, v) in salida.as_object().unwrap() {
        completo.insert(k.clone(), v.clone());
    }
    Value::Object(completo)
}

/// Ejecuta la acción de mantenimiento en segundo plano (nunca lanza).
fn hilo_mantenimiento(accion: &str) {
    let Some((_, argv, etiqueta)) = MANTENIMIENTO_ACCIONES.iter().find(|a| a.0 == accion) else {
        return;
    };
    let argv: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
    let etiqueta = etiqueta.to_string();
    let accion = accion.to_string();

    {
        let mut g = mant_estado().lock().unwrap_or_else(|e| e.into_inner());
        if g.activo {
            // El hueco ya fue reservado por `reservar_mantenimiento` en el
            // llamador (misma acción/etiqueta): no se reescribe el estado.
        } else {
            // Defensa en profundidad: si nadie reservó el hueco, se reclama
            // aquí con los mismos valores.
            *g = EstadoMantenimiento {
                activo: true,
                accion: Some(accion.clone()),
                etiqueta: etiqueta.clone(),
                inicio: Some(ahora_epoch()),
                fin: None,
                duracion_s: None,
                codigo: None,
                ok: None,
                salida: String::new(),
                error: None,
            };
        }
    }
    let marca = api_common::marca_local();
    api_common::escribir_log(&[
        format!("=== Sistema {marca} — Mantenimiento ==="),
        format!("INICIO | {accion} | {}", argv.join(" ")),
    ]);
    // SFC/DISM pueden tardar bastantes minutos: margen amplio de 1 hora.
    let args_ref: Vec<&str> = argv[1..].iter().map(String::as_str).collect();
    let (rc, out, err) =
        crate::red::ejecutar_proceso_publico(&argv[0], &args_ref, Duration::from_secs(3600));
    let salida = limpiar_salida(&out);
    let error = limpiar_salida(&err);
    let (codigo, ok) = if rc == -1 && !error.is_empty() {
        // Timeout o fallo de spawn: se reporta con el mensaje del runner.
        (-1, false)
    } else {
        (rc, rc == 0)
    };
    let inicio = mant_estado()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .inicio
        .unwrap_or_else(ahora_epoch);
    let duracion = redondear_1(ahora_epoch() - inicio);
    {
        let mut g = mant_estado().lock().unwrap_or_else(|e| e.into_inner());
        g.activo = false;
        g.fin = Some(ahora_epoch());
        g.duracion_s = Some(duracion);
        g.codigo = Some(codigo);
        g.ok = Some(ok);
        g.salida = salida.clone();
        g.error = if error.is_empty() {
            None
        } else {
            Some(error.clone())
        };
    }
    // v2.1 (I11): el LOG recibe solo los hitos 10/50/90/100 % de la barra de
    // progreso, no cada tick \r (g.salida conserva la salida completa para la UI).
    let cola_salida: String = if salida.is_empty() {
        "(sin salida)".to_string()
    } else {
        log_hitos_progreso(&salida)
    };
    api_common::escribir_log(&[
        format!(
            "FIN | {accion} | código={codigo} | duración={duracion}s | ok={}",
            ok
        ),
        cola_salida,
    ]);
    let _ = Instant::now();
}

/// Lanza la acción validada en un hilo daemon (el handler ya validó catálogo,
/// solapamiento y administrador).
pub fn iniciar_mantenimiento_hilo(accion: &str) {
    let accion = accion.to_string();
    std::thread::spawn(move || hilo_mantenimiento(&accion));
}

// ---------------------------------------------------------------------------
// 3) Centro de rescate: catálogo cerrado de acciones rápidas
// ---------------------------------------------------------------------------

/// Lanza un proceso desacoplado sin esperar su salida (explorer.exe), con
/// CREATE_NO_WINDOW para que no destelle ninguna consola.
fn lanzar_proceso(programa: &str) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    Command::new(programa)
        .stdin(Stdio::null())
        .creation_flags(0x0800_0000)
        .spawn()?;
    Ok(())
}

/// Reinicia explorer.exe (taskkill /f /im explorer.exe + relanzarlo). Si
/// explorer no estaba en ejecución, taskkill falla y simplemente se relanza.
fn reiniciar_explorer() -> Value {
    let (rc, out, err) = crate::red::ejecutar_proceso_publico(
        "taskkill",
        &["/f", "/im", "explorer.exe"],
        Duration::from_secs(20),
    );
    let mut detalle: String = [err.trim(), out.trim()]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or("")
        .to_string();
    if rc != 0 && detalle.is_empty() {
        detalle = format!("taskkill devolvió el código {rc}");
    }
    if lanzar_proceso("explorer.exe").is_err() {
        // v2.2 lote 7: código estructurado (`be_explorer_no_relanzado`).
        return json!({
            "ok": false,
            "codigo": "explorer_no_relanzado",
            "mensaje": "Explorer se cerró pero no pudo relanzarse",
            "detalle": detalle,
        });
    }
    // v2.2 lote 7: código estructurado (`be_explorer_reiniciado`).
    json!({
        "ok": true,
        "codigo": "explorer_reiniciado",
        "mensaje": "Explorer reiniciado: la barra de tareas y el Escritorio se han recargado.",
        "detalle": detalle.chars().take(200).collect::<String>(),
    })
}

/// Reinicia el servicio «Audio de Windows» (Audiosrv) vía Win32 SCM nativo.
/// También detiene y vuelve a levantar sus servicios dependientes activos.
/// Requiere administrador.
fn reiniciar_audio() -> Value {
    if !config::es_admin() {
        // v2.2 lote 7: código estructurado (`be_audio_requiere_admin`).
        return json!({
            "ok": false,
            "codigo": "audio_requiere_admin",
            "mensaje": "Reiniciar el servicio de audio requiere privilegios de administrador.",
            "detalle": "",
        });
    }
    if let Err(detalle) = crate::win_scm::reiniciar_servicio("Audiosrv", Duration::from_secs(60)) {
        // v2.2 lote 7: código estructurado (`be_audio_reinicio_fallido`).
        return json!({
            "ok": false,
            "codigo": "audio_reinicio_fallido",
            "mensaje": "No se pudo reiniciar el servicio de audio.",
            "detalle": detalle.chars().take(240).collect::<String>(),
        });
    }
    json!({
        "ok": true,
        "mensaje": "Servicio de audio reiniciado (Audiosrv).",
        "detalle": "",
    })
}

/// Borra SOLO iconcache_*.db y thumbcache_*.db de la caché de iconos de
/// Explorer. Los archivos bloqueados se cuentan como «bloqueados»: no son un
/// error fatal.
fn limpiar_cache_iconos() -> Value {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| {
        let perfil = std::env::var("USERPROFILE").unwrap_or_else(|_| ".".to_string());
        format!("{perfil}\\AppData\\Local")
    });
    let carpeta = std::path::Path::new(&base)
        .join("Microsoft")
        .join("Windows")
        .join("Explorer");
    let mut eliminados = 0usize;
    let mut bloqueados = 0usize;
    let patron = |nombre: &str, prefijo: &str| -> bool {
        let bajo = nombre.to_lowercase();
        bajo.starts_with(prefijo) && bajo.ends_with(".db")
    };
    let lectura = std::fs::read_dir(&carpeta);
    if let Ok(lectura) = lectura {
        for entrada in lectura.filter_map(|e| e.ok()) {
            let nombre = entrada.file_name().to_string_lossy().to_string();
            let coincide = patron(&nombre, "iconcache_") || patron(&nombre, "thumbcache_");
            if !coincide {
                continue;
            }
            match std::fs::remove_file(entrada.path()) {
                Ok(_) => eliminados += 1,
                Err(_) => bloqueados += 1,
            }
        }
    }
    if eliminados == 0 && bloqueados == 0 {
        return json!({
            "ok": true,
            "mensaje": "La caché de iconos ya estaba vacía.",
            "detalle": "",
        });
    }
    let mut mensaje = format!("Caché de iconos limpiada: {eliminados} archivo(s) eliminado(s)");
    if bloqueados > 0 {
        mensaje.push_str(&format!(", {bloqueados} bloqueado(s) por Explorer"));
    }
    mensaje.push_str(". Los iconos se regeneran al recargar el Escritorio.");
    json!({ "ok": true, "mensaje": mensaje, "detalle": "" })
}

/// Purga la caché de descargas de Windows Update
/// (SoftwareDistribution\Download) parando antes el servicio wuauserv.
/// Requiere administrador.
/// Orquestación ÚNICA de la purga de la caché de Windows Update (v2.2 I2):
/// detiene wuauserv (rc=2 = «ya detenido» → se audita como ÉXITO), ejecuta
/// `purgar` (el borrado concreto lo decide el llamador: conteo simple de
/// elementos en esta acción de rescate, o `vaciar_contenido` con
/// clasificación de permisos/en uso desde api_limpieza) y reinicia wuauserv
/// SIEMPRE. Audita los dos pasos del servicio en dstforge_log.txt y devuelve
/// un `ResultadoWu` con campos NOMBRADOS (IMP-04): la tupla posicional
/// `(rc_stop, rc_start, T)` llevaba el código de `net stop` leído como el de
/// `net start` en `purgar_windows_update`.
pub(crate) struct ResultadoWu<T> {
    /// Código de `net stop wuauserv` (2 = ya estaba detenido: éxito).
    pub(crate) rc_stop: i32,
    /// Código de `net start wuauserv` (0 = reiniciado correctamente).
    pub(crate) rc_start: i32,
    /// Datos devueltos por el `purgar` del llamador.
    pub(crate) datos: T,
}

/// ¿Falló el reinicio del servicio wuauserv? (IMP-04) Depende SOLO de
/// `rc_start`: un `rc_stop != 0` (servicio ya detenido) no es fallo de
/// reinicio.
fn fallo_reinicio_wu<T>(resultado: &ResultadoWu<T>) -> bool {
    resultado.rc_start != 0
}

pub(crate) fn purgar_wu_con_servicio<T>(purgar: impl FnOnce() -> T) -> ResultadoWu<T> {
    const SERVICIO: &str = "wuauserv";
    // Contrato compatible con `net stop`: 0 = detenido ahora, 2 = ya estaba
    // detenido (éxito), 1 = error.
    let rc_stop = match crate::win_scm::detener_servicio(SERVICIO, Duration::from_secs(60)) {
        Ok(true) => 0,
        Ok(false) => 2,
        Err(_) => 1,
    };
    let estado_stop = if rc_stop == 2 {
        format!("rc={rc_stop} (ya detenido: éxito)")
    } else {
        format!("rc={rc_stop}")
    };
    api_common::escribir_log(&[format!(
        "[{}] WU | scm stop {SERVICIO} | {estado_stop}",
        api_common::marca_local()
    )]);
    let resultado = purgar();
    let rc_start = match crate::win_scm::iniciar_servicio(SERVICIO, Duration::from_secs(60)) {
        Ok(()) => 0,
        Err(_) => 1,
    };
    api_common::escribir_log(&[format!(
        "[{}] WU | scm start {SERVICIO} | rc={rc_start}",
        api_common::marca_local()
    )]);
    ResultadoWu {
        rc_stop,
        rc_start,
        datos: resultado,
    }
}

fn purgar_windows_update() -> Value {
    if !config::es_admin() {
        return json!({
            "ok": false,
            "mensaje": "Purgar la caché de Windows Update requiere privilegios de administrador.",
            "detalle": "",
        });
    }
    let carpeta = {
        let unidad = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
        std::path::Path::new(unidad.trim_end_matches('\\'))
            .join("Windows")
            .join("SoftwareDistribution")
            .join("Download")
    };
    // v2.2 I2: el stop/purge/start vive en purgar_wu_con_servicio (único).
    let resultado = purgar_wu_con_servicio(|| {
        let mut eliminados = 0usize;
        let mut errores = 0usize;
        if carpeta.is_dir() {
            if let Ok(lectura) = std::fs::read_dir(&carpeta) {
                for entrada in lectura.filter_map(|e| e.ok()) {
                    let ruta = entrada.path();
                    let resultado = if ruta.is_dir() {
                        std::fs::remove_dir_all(&ruta)
                    } else {
                        std::fs::remove_file(&ruta)
                    };
                    match resultado {
                        Ok(_) => eliminados += 1,
                        Err(_) => errores += 1,
                    }
                }
            }
        }
        (eliminados, errores)
    });
    let (eliminados, errores) = resultado.datos;
    // IMP-04: el fallo de reinicio se evalúa sobre `rc_start` (antes se leía
    // el `rc_stop` en esa posición, así que un «ya detenido» (rc=2) se
    // reportaba como servicio no reiniciado).
    if fallo_reinicio_wu(&resultado) {
        return json!({
            "ok": false,
            "mensaje": "Se purgó la caché pero el servicio de Windows Update no se reinició.",
            "detalle": format!("net start devolvió el código {}", resultado.rc_start),
        });
    }
    if errores > 0 {
        return json!({
            "ok": true,
            "mensaje": format!("Caché de Windows Update purgada ({eliminados} elemento(s); {errores} en uso)."),
            "detalle": "",
        });
    }
    json!({
        "ok": true,
        "mensaje": format!("Caché de Windows Update purgada ({eliminados} elemento(s)). El servicio wuauserv se reinició."),
        "detalle": "",
    })
}

// ---------------------------------------------------------------------------
// Rescate avanzado (v2.0.x): purga de RAM standby + reparación DISM+SFC
// ---------------------------------------------------------------------------

// FFI de ntdll para la purga nativa de la lista standby (sin PowerShell):
// NtSetSystemInformation(SystemMemoryListInformation=80, comando=4) exige el
// privilegio SeProfileSingleProcessPrivilege habilitado en el token.
#[link(name = "ntdll")]
extern "system" {
    fn NtSetSystemInformation(
        system_information_class: u32,
        system_information: *mut std::ffi::c_void,
        system_information_length: u32,
    ) -> i32;
    fn RtlAdjustPrivilege(
        privilege: u32,
        enable: i32,
        for_current_thread: i32,
        was_enabled: *mut i32,
    ) -> i32;
}

/// Clase de información de memoria para listas de memoria del sistema.
const SYSTEM_MEMORY_LIST_INFORMATION: u32 = 80;
/// Comando: purga la lista STANDBY (caché reconstruible; no toca la activa).
const MEMORY_PURGE_STANDBY_LIST: u32 = 4;
/// SeProfileSingleProcessPrivilege (nivel 1 en RtlAdjustPrivilege).
const SE_PROFILE_SINGLE_PROCESS_PRIVILEGE: u32 = 8;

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
    ull_avail_extended_virtual: u64,
}

#[link(name = "kernel32")]
extern "system" {
    fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
}

/// Memoria FÍSICA disponible ahora (MB), vía GlobalMemoryStatusEx.
fn memoria_disponible_mb() -> u64 {
    let mut estado = MemoryStatusEx {
        dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
        dw_memory_load: 0,
        ull_total_phys: 0,
        ull_avail_phys: 0,
        ull_total_page_file: 0,
        ull_avail_page_file: 0,
        ull_total_virtual: 0,
        ull_avail_virtual: 0,
        ull_avail_extended_virtual: 0,
    };
    let ok = unsafe { GlobalMemoryStatusEx(&mut estado) };
    if ok == 0 {
        return 0;
    }
    estado.ull_avail_phys / (1024 * 1024)
}

/// Purga la lista STANDBY de memoria (caché de páginas ya guardadas en RAM
/// que Windows reconstruye bajo demanda). Libera RAM "en espera" para juegos
/// y cargas pesadas. Requiere administrador (SeProfileSingleProcess).
fn purgar_ram_standby() -> Value {
    if !config::es_admin() {
        return json!({
            "ok": false,
            "mensaje": "Purgar la RAM standby requiere privilegios de administrador.",
            "detalle": "",
        });
    }
    // Habilitar el privilegio en el token del proceso actual.
    let mut habilitado = 0i32;
    let st_priv =
        unsafe { RtlAdjustPrivilege(SE_PROFILE_SINGLE_PROCESS_PRIVILEGE, 1, 0, &mut habilitado) };
    if st_priv != 0 {
        return json!({
            "ok": false,
            "mensaje": "No se pudo habilitar el privilegio SeProfileSingleProcess.",
            "detalle": format!("NTSTATUS 0x{:08X}", st_priv as u32),
        });
    }
    let antes = memoria_disponible_mb();
    let comando = MEMORY_PURGE_STANDBY_LIST;
    let st = unsafe {
        NtSetSystemInformation(
            SYSTEM_MEMORY_LIST_INFORMATION,
            &comando as *const u32 as *mut std::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        )
    };
    if st != 0 {
        return json!({
            "ok": false,
            "mensaje": "Windows rechazó la purga de la lista standby.",
            "detalle": format!("NTSTATUS 0x{:08X}", st as u32),
        });
    }
    let liberados = memoria_disponible_mb().saturating_sub(antes);
    json!({
        "ok": true,
        "mensaje": format!("RAM standby purgada: ~{liberados} MB liberados. Windows reconstruirá esta caché bajo demanda."),
        "detalle": "",
    })
}

/// Reparación completa del sistema en SEGUNDO PLANO (DISM RestoreHealth +
/// SFC /scannow en secuencia). Reutiliza el estado global de mantenimiento
/// (GET /api/sistema/mantenimiento/estado lo sondea el frontend) con una
/// clave propia fuera del catálogo de mantenimiento. Nunca lanza.
fn hilo_reparar_sistema() {
    {
        let mut g = mant_estado().lock().unwrap_or_else(|e| e.into_inner());
        if !g.activo {
            // Defensa en profundidad: el hueco normal lo reserva
            // `reservar_mantenimiento` en el llamador (bajo MANT_LOCK).
            *g = EstadoMantenimiento {
                activo: true,
                accion: Some("reparar_sistema".to_string()),
                etiqueta: "Reparación del sistema (DISM RestoreHealth + SFC /scannow)".to_string(),
                inicio: Some(ahora_epoch()),
                fin: None,
                duracion_s: None,
                codigo: None,
                ok: None,
                salida: String::new(),
                error: None,
            };
        }
    }
    let marca = api_common::marca_local();
    api_common::escribir_log(&[
        format!("=== Sistema {marca} — Rescate ==="),
        format!("[{marca}] INICIO | reparar_sistema | DISM /RestoreHealth + sfc /scannow"),
    ]);
    let t0 = Instant::now();
    // 1) DISM: repara la imagen de componentes (puede tardar ~20-30 min).
    let (rc_dism, out_dism, err_dism) = crate::red::ejecutar_proceso_publico(
        "DISM",
        &["/Online", "/Cleanup-Image", "/RestoreHealth"],
        Duration::from_secs(3600),
    );
    // 2) SFC: comprueba/repara archivos protegidos del sistema.
    let (rc_sfc, out_sfc, err_sfc) =
        crate::red::ejecutar_proceso_publico("sfc", &["/scannow"], Duration::from_secs(3600));
    let salida = limpiar_salida(&format!(
        "{}\r\n{}\r\n{}",
        limpiar_salida(&out_dism),
        limpiar_salida(&out_sfc),
        limpiar_salida(&err_sfc)
    ));
    let error = limpiar_salida(&err_dism);
    let duracion = redondear_1(t0.elapsed().as_secs_f64());
    let ok = rc_dism == 0 && rc_sfc == 0;
    {
        let mut g = mant_estado().lock().unwrap_or_else(|e| e.into_inner());
        g.activo = false;
        g.fin = Some(ahora_epoch());
        g.duracion_s = Some(duracion);
        g.codigo = Some(if ok { 0 } else { rc_dism.max(rc_sfc) });
        g.ok = Some(ok);
        g.salida = salida.clone();
        g.error = if error.is_empty() { None } else { Some(error) };
    }
    // v2.1 (I11): el LOG recibe solo los hitos 10/50/90/100 % de la barra de
    // progreso, no cada tick \r (g.salida conserva la salida completa para la UI).
    let cola_salida: String = if salida.is_empty() {
        "(sin salida)".to_string()
    } else {
        log_hitos_progreso(&salida)
    };
    api_common::escribir_log(&[
        format!(
            "[{marca}] FIN | reparar_sistema | dism={rc_dism} sfc={rc_sfc} | duración={duracion}s | ok={ok}"
        ),
        cola_salida,
    ]);
}

/// Estado gaming de solo lectura (v2.0.x): Modo Juego (HKCU), HAGS (HKLM) y
/// VBS/Core isolation (Win32_DeviceGuard). Nunca falla: cada badge tolera su
/// propio «desconocido». Modo Juego y HAGS se leen de forma nativa vía
/// `crate::win_reg::leer_valor`; PowerShell consulta solo `Win32_DeviceGuard`.
fn estado_gaming() -> Value {
    let mut hg = json!({ "estado": "desconocido", "valor": Value::Null });
    if let (true, _, Some(val)) = crate::win_reg::leer_valor(
        "HKCU",
        "Software\\Microsoft\\GameBar",
        "AutoGameModeEnabled",
    ) {
        if let Some(v) = val.as_i64() {
            hg = json!({ "estado": if v != 0 { "activado" } else { "desactivado" }, "valor": v });
        }
    }

    let mut hw = json!({ "estado": "desconocido", "valor": Value::Null });
    if let (true, _, Some(val)) = crate::win_reg::leer_valor(
        "HKLM",
        "SYSTEM\\CurrentControlSet\\Control\\GraphicsDrivers",
        "HwSchMode",
    ) {
        if let Some(v) = val.as_i64() {
            // HwSchMode 2 = activado; 1 (o ausente en builds viejos) = desactivado.
            hw = json!({ "estado": if v == 2 { "activado" } else { "desactivado" }, "valor": v });
        }
    }

    let script = "\
$ErrorActionPreference='SilentlyContinue';\
try{\
$g=Get-CimInstance -Namespace 'root\\Microsoft\\Windows\\DeviceGuard' -ClassName Win32_DeviceGuard;\
if($null -ne $g){\
$srv=($g.SecurityServicesRunning | ForEach-Object { [string]$_ }) -join ',';\
'vg=OK|'+$g.VirtualizationBasedSecurityStatus+'|'+$srv\
}else{'vg=NOTFOUND'}\
}catch{'vg=FALLO'}";
    let (rc, out, _err) = ps_script(script, Duration::from_secs(25));
    let mut vg =
        json!({ "estado": "desconocido", "valor": Value::Null, "servicios": Vec::<u32>::new() });
    if rc == 0 {
        for linea in out.lines() {
            let linea = linea.trim();
            if let Some(resto) = linea.strip_prefix("vg=") {
                if let Some(campo) = resto.strip_prefix("OK|") {
                    let partes: Vec<&str> = campo.split('|').collect();
                    let estado_num = partes
                        .first()
                        .and_then(|s| s.trim().parse::<i64>().ok())
                        .unwrap_or(-1);
                    let servicios: Vec<u32> = partes
                        .get(1)
                        .map(|s| {
                            s.split(',')
                                .filter_map(|x| x.trim().parse::<u32>().ok())
                                .collect()
                        })
                        .unwrap_or_default();
                    let estado = match estado_num {
                        2 => "activado",
                        1 => "habilitado_sin_ejecutar",
                        _ => "desactivado",
                    };
                    vg = json!({ "estado": estado, "valor": estado_num, "servicios": servicios });
                }
            }
        }
    }
    json!({
        "ok": true,
        "modo_juego": hg,
        "hags": hw,
        "vbs": vg,
    })
}

/// Catálogo CERRADO de acciones de rescate (orden alfabético para las
/// respuestas 400). El enrutador rechaza cualquier otra clave con 400.
fn acciones_rescate() -> Vec<&'static str> {
    vec![
        "limpiar_cache_iconos",
        "purgar_ram_standby",
        "purgar_windows_update",
        "reiniciar_audio",
        "reiniciar_explorer",
        "reparar_sistema",
    ]
}

/// Lanza la reparación DISM+SFC (rescate avanzado): valida admin y que no
/// haya tarea de mantenimiento en curso, y arranca el hilo en segundo plano.
fn reparar_sistema_rescate() -> Value {
    if !config::es_admin() {
        return json!({
            "ok": false,
            "mensaje": "La reparación DISM+SFC requiere privilegios de administrador.",
            "detalle": "",
        });
    }
    // MEN-01: `reservar_mantenimiento` toma MANT_LOCK antes de comprobar
    // MANT_ESTADO y lo mantiene tomado durante la transición a
    // `activo = true`: entre comprobar y lanzar el hilo ya no cabe otra
    // tarea de mantenimiento (antes esa ventana permitía dos en paralelo).
    if let Err(ocupada) = reservar_mantenimiento(
        "reparar_sistema",
        "Reparación del sistema (DISM RestoreHealth + SFC /scannow)",
    ) {
        return json!({
            "ok": false,
            "mensaje": "Ya hay una tarea de mantenimiento o reparación en curso; espera a que termine.",
            "detalle": ocupada,
        });
    }
    let lanzado = std::thread::Builder::new()
        .name("dstforge-reparar-sistema".to_string())
        .spawn(hilo_reparar_sistema)
        .is_ok();
    if !lanzado {
        // Sin hilo que ejecute la reparación: se libera el hueco reservado.
        liberar_mantenimiento();
        return json!({
            "ok": false,
            "mensaje": "No se pudo iniciar la reparación en segundo plano.",
            "detalle": "",
        });
    }
    json!({
        "ok": true,
        "mensaje": "Reparación DISM+SFC iniciada en segundo plano (puede tardar 20-40 min). Sigue el progreso en «Mantenimiento».",
        "detalle": "",
    })
}

/// Ejecuta una acción del catálogo cerrado y la audita en dstforge_log.txt.
/// Devuelve {"ok", "mensaje", "detalle"}; `None` si la acción no está en el
/// catálogo (el enrutador la traduce a 400).
pub fn ejecutar_rescate(accion: &str) -> Option<Value> {
    let resultado = match accion {
        "reiniciar_explorer" => reiniciar_explorer(),
        "reiniciar_audio" => reiniciar_audio(),
        "limpiar_cache_iconos" => limpiar_cache_iconos(),
        "purgar_windows_update" => purgar_windows_update(),
        "purgar_ram_standby" => purgar_ram_standby(),
        "reparar_sistema" => reparar_sistema_rescate(),
        _ => return None,
    };
    let marca = api_common::marca_local();
    api_common::escribir_log(&[
        format!("=== Sistema {marca} — Rescate ==="),
        format!("[{marca}] INICIO | {accion}"),
    ]);
    let ok = resultado
        .get("ok")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mensaje = resultado
        .get("mensaje")
        .and_then(Value::as_str)
        .unwrap_or("")
        .chars()
        .take(180)
        .collect::<String>();
    api_common::escribir_log(&[format!("[{marca}] FIN | {accion} | ok={ok} | {mensaje}")]);
    Some(resultado)
}

// ---------------------------------------------------------------------------
// Handlers HTTP (contratos exactos de AAL/limpieza.py + static/app.js)
// ---------------------------------------------------------------------------

/// `GET /api/sistema/inicio`: lista combinada (activas de las tres fuentes +
/// deshabilitadas del respaldo) + «admin».
pub async fn api_inicio() -> Response {
    match api_common::bloqueante(listar_inicios).await {
        Ok(entradas) => api_common::json_resp(json!({
            "ok": true,
            "entradas": entradas,
            "admin": config::es_admin(),
        })),
        Err(e) => api_common::json_error(500, &format!("No se pudo listar el inicio: {e}")),
    }
}

/// `POST /api/sistema/inicio/toggle` `{accion, id?, nombre?, ambito?, origen?}`.
pub async fn api_inicio_toggle(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let valor = api_common::cuerpo_json(&body);
    let texto = |clave: &str| {
        valor
            .get(clave)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let accion = texto("accion");
    let id_entrada = texto("id");
    let nombre = texto("nombre");
    let ambito = texto("ambito");
    let mut origen = texto("origen").to_lowercase();
    if !matches!(origen.as_str(), "registro" | "carpeta" | "tarea") {
        origen.clear();
    }
    if accion != "deshabilitar" && accion != "habilitar" {
        return api_common::json_error(400, &format!("Acción no válida: {accion}"));
    }
    if id_entrada.is_empty() && nombre.is_empty() {
        return api_common::json_error(400, "Falta el id o el nombre de la entrada");
    }
    if nombre.chars().count() > 260 || nombre.contains('"') {
        return api_common::json_error(400, "Nombre de entrada no válido");
    }
    match api_common::bloqueante(move || {
        toggle_inicio(&accion, &id_entrada, &nombre, &ambito, &origen)
    })
    .await
    {
        Ok((ok, mensaje)) => api_common::json_resp(json!({ "ok": ok, "mensaje": mensaje })),
        Err(e) => api_common::json_error(500, &format!("No se pudo cambiar el inicio: {e}")),
    }
}

/// `GET /api/sistema/mantenimiento/estado`: estado de la tarea SFC/DISM en
/// segundo plano (no bloquea) + catálogo ordenado.
pub async fn api_mantenimiento_estado() -> Response {
    api_common::json_resp(json!({
        "ok": true,
        "estado": estado_mantenimiento(),
        "acciones": acciones_mantenimiento_ordenadas(),
    }))
}

/// `POST /api/sistema/mantenimiento/iniciar` `{accion}`: lanza SFC/DISM en un
/// hilo daemon (catálogo cerrado). 400 acción inválida, 409 en curso,
/// 403 sin administrador.
pub async fn api_mantenimiento_iniciar(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let valor = api_common::cuerpo_json(&body);
    let accion = valor
        .get("accion")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if !MANTENIMIENTO_ACCIONES.iter().any(|a| a.0 == accion) {
        return api_common::json_resp_codigo(
            400,
            json!({
                "error": format!("Acción no válida: {accion}"),
                "acciones": acciones_mantenimiento_ordenadas(),
            }),
        );
    }
    // MEN-01: la comprobación de «ocupado» y la transición a `activo = true`
    // ocurren dentro de `reservar_mantenimiento` con MANT_LOCK tomada: dos
    // peticiones concurrentes no pueden pasar ambas el filtro.
    let etiqueta = MANTENIMIENTO_ACCIONES
        .iter()
        .find(|a| a.0 == accion.as_str())
        .map(|a| a.2)
        .unwrap_or("");
    if let Err(ocupada) = reservar_mantenimiento(&accion, etiqueta) {
        return api_common::json_error(
            409,
            &format!("Ya hay una tarea de mantenimiento en curso: {ocupada}"),
        );
    }
    if !config::es_admin() {
        liberar_mantenimiento();
        return api_common::json_error(
            403,
            "SFC y DISM requieren privilegios de administrador; ejecuta DSTForge como administrador",
        );
    }
    iniciar_mantenimiento_hilo(&accion);
    api_common::json_resp(json!({
        "ok": true,
        "mensaje": "Mantenimiento iniciado en segundo plano",
    }))
}

/// `POST /api/sistema/rescate` `{accion}`: acción rápida del catálogo
/// CERRADO. 400 si la acción no existe; nunca se ejecuta nada arbitrario.
pub async fn api_rescate(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let valor = api_common::cuerpo_json(&body);
    let accion = valor
        .get("accion")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if !acciones_rescate().contains(&accion.as_str()) {
        return api_common::json_resp_codigo(
            400,
            json!({
                "error": format!("Acción de rescate no válida: {accion}"),
                "acciones": acciones_rescate(),
            }),
        );
    }
    let accion_hilo = accion.clone();
    match api_common::bloqueante(move || ejecutar_rescate(&accion_hilo)).await {
        // v2.2 lote 7: el `codigo` estructurado del resultado (Explorer/Audio)
        // se propaga para que el frontend lo traduzca (`be_*`); null si la
        // acción no emite código (retrocompatible).
        Ok(Some(resultado)) => api_common::json_resp(json!({
            "ok": resultado.get("ok").and_then(Value::as_bool).unwrap_or(false),
            "codigo": resultado.get("codigo").and_then(Value::as_str),
            "mensaje": resultado.get("mensaje").and_then(Value::as_str).unwrap_or(""),
            "detalle": resultado.get("detalle").and_then(Value::as_str).unwrap_or(""),
        })),
        Ok(None) => api_common::json_error(400, &format!("Acción de rescate no válida: {accion}")),
        Err(e) => api_common::json_error(500, &format!("No se pudo ejecutar el rescate: {e}")),
    }
}

/// `GET /api/sistema/estado_gaming`: badges de solo lectura del estado gaming
/// (Modo Juego HKCU, HAGS HKLM, VBS/Core Isolation vía Win32_DeviceGuard).
pub async fn api_estado_gaming() -> Response {
    match api_common::bloqueante(estado_gaming).await {
        Ok(valor) => api_common::json_resp(valor),
        Err(e) => {
            api_common::json_error(500, &format!("No se pudo consultar el estado gaming: {e}"))
        }
    }
}

// ---------------------------------------------------------------------------
// Pruebas unitarias (lógica pura: SHA-1, catálogos, limpieza de salida)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn sha1_vector_oficial() {
        // Vector oficial FIPS 180-1: sha1("abc").
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(sha1_hex(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(
            sha1_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
    }

    #[test]
    fn id_entrada_estable_y_corto() {
        let id =
            id_entrada_inicio("HKCU|Software\\Microsoft\\Windows\\CurrentVersion\\Run|OneDrive");
        assert_eq!(id.len(), 12);
        assert!(id.chars().all(|c| c.is_ascii_hexdigit()));
        // Estable entre llamadas y sensible al contenido.
        assert_eq!(
            id,
            id_entrada_inicio("HKCU|Software\\Microsoft\\Windows\\CurrentVersion\\Run|OneDrive")
        );
        assert_ne!(
            id,
            id_entrada_inicio("HKCU|Software\\Microsoft\\Windows\\CurrentVersion\\Run|Otro")
        );
    }

    #[test]
    fn limpiar_salida_quita_nulos_y_colapsa_blancos() {
        assert_eq!(limpiar_salida(""), "");
        assert_eq!(limpiar_salida("a\0b\0c"), "abc");
        // Bloques de líneas en blanco colapsados a dos saltos.
        let salida = limpiar_salida("uno\r\n\r\n\r\n\r\ndos");
        assert!(salida.starts_with("uno"));
        assert!(salida.ends_with("dos"));
        assert!(!salida.contains("\r\n\r\n\r\n"));
    }

    #[test]
    fn catalogo_mantenimiento_cerrado() {
        // Claves exactas del catálogo (5) y argv exactos de WinSxS.
        let claves = acciones_mantenimiento_ordenadas();
        assert_eq!(
            claves,
            vec!["dism_check", "dism_restore", "dism_scan", "sfc", "winsxs"]
        );
        let winsxs = MANTENIMIENTO_ACCIONES
            .iter()
            .find(|a| a.0 == "winsxs")
            .unwrap();
        assert_eq!(
            winsxs.1,
            &[
                "DISM",
                "/Online",
                "/Cleanup-Image",
                "/StartComponentCleanup"
            ][..]
        );
        // Acciones inventadas no existen.
        assert!(MANTENIMIENTO_ACCIONES.iter().all(|a| a.0 != "del_c_disk"));
    }

    #[test]
    fn catalogo_rescate_cerrado() {
        // v2.0.x: 6 acciones (las 4 clásicas + purga RAM standby + DISM/SFC).
        let acciones = acciones_rescate();
        assert_eq!(
            acciones,
            vec![
                "limpiar_cache_iconos",
                "purgar_ram_standby",
                "purgar_windows_update",
                "reiniciar_audio",
                "reiniciar_explorer",
                "reparar_sistema",
            ]
        );
        // Acción arbitraria: ejecutar_rescate devuelve None (el handler 400).
        assert!(ejecutar_rescate("format_c_disk").is_none());
        assert!(ejecutar_rescate("").is_none());
        // Whitelist estricta: nada se ejecuta fuera del catálogo cerrado.
        assert!(ejecutar_rescate("purgar_ram_standby; shutdown").is_none());
        assert!(ejecutar_rescate("REPARAR_SISTEMA").is_none());
    }

    #[test]
    fn rescate_avanzado_constantes_ffi() {
        // Constantes del protocolo de purga standby (documentadas por Windows:
        // SystemMemoryListInformation=80, MemoryPurgeStandbyList=4 y el
        // privilegio SeProfileSingleProcess).
        assert_eq!(SYSTEM_MEMORY_LIST_INFORMATION, 80);
        assert_eq!(MEMORY_PURGE_STANDBY_LIST, 4);
        assert_eq!(SE_PROFILE_SINGLE_PROCESS_PRIVILEGE, 8);
    }

    #[test]
    fn toggle_rechaza_accion_invalida() {
        // Validación pura: no se toca el sistema (la acción sale antes).
        let (ok, mensaje) = toggle_inicio("borrar_todo", "", "x", "", "");
        assert!(!ok);
        assert_eq!(mensaje, "Acción no válida: borrar_todo");
        let (ok, mensaje) = toggle_inicio("deshabilitar", "", "", "", "");
        assert!(!ok);
        assert_eq!(mensaje, "Falta el id o el nombre de la entrada");
    }

    #[test]
    fn extraer_json_conserva_arrays_y_escapes() {
        // Bloque con llaves/corchetes dentro de strings (caso histórico).
        let texto = "preámbulo {\"C:\\\\App [2026].lnk\": \"C:\\\\app.exe\"} post";
        let datos = extraer_json_lista(texto).unwrap();
        assert_eq!(
            datos.get("C:\\App [2026].lnk").and_then(Value::as_str),
            Some("C:\\app.exe")
        );
        // Array de objetos.
        let datos = extraer_json_lista("[{\"A\":1},{\"A\":2}]").unwrap();
        assert_eq!(a_lista(Some(&datos)).len(), 2);
        // Sin JSON: None.
        assert!(extraer_json_lista("sin json").is_none());
        // Bloque incompleto: se ignora.
        assert!(extraer_json_lista("{\"a\": 1").is_none());
    }

    #[test]
    fn resumen_entrada_por_origen() {
        let registro = json!({"origen": "registro", "colmena": "HKCU", "nombre": "OneDrive"});
        assert_eq!(resumen_entrada(&registro), "HKCU\\OneDrive");
        let carpeta = json!({"origen": "carpeta", "ruta": "C:\\x\\y.lnk"});
        assert_eq!(resumen_entrada(&carpeta), "C:\\x\\y.lnk");
        let tarea = json!({"origen": "tarea", "task_path": "\\MiTarea\\", "task_name": "Job"});
        assert_eq!(resumen_entrada(&tarea), "\\MiTarea\\Job");
    }

    #[test]
    fn ambito_respaldo_deriva_de_colmena() {
        let antigua = json!({"colmena": "HKLM"}); // sin campo origen
        assert_eq!(ambito_respaldo(&antigua), "Sistema");
        let nueva = json!({"origen": "carpeta", "ambito": "Usuario"});
        assert_eq!(ambito_respaldo(&nueva), "Usuario");
    }

    #[test]
    fn mensaje_deshabilitado_por_fuente() {
        assert!(mensaje_deshabilitado("registro", false).contains("dstforge_startup_backup.json"));
        assert!(mensaje_deshabilitado("carpeta", false).contains("startup_disabled/"));
        assert!(mensaje_deshabilitado("tarea", false).contains("reversible"));
        assert!(mensaje_deshabilitado("desconocido", false).contains("registrada"));
        // Ítem 9 del lote v2.2: variantes EN del aviso verde.
        assert!(mensaje_deshabilitado("registro", true).starts_with("disabled"));
        assert!(mensaje_deshabilitado("carpeta", true).contains("startup_disabled/"));
        assert!(mensaje_deshabilitado("tarea", true).contains("reversible"));
        assert!(mensaje_deshabilitado("desconocido", true).contains("recorded"));
    }

    #[test]
    fn escapa_comillas_simiples() {
        assert_eq!(escapa_ps("O'Brien"), "O''Brien");
        assert_eq!(escapa_ps("normal"), "normal");
    }

    /// IMP-04: los códigos del servicio viajan con nombre; un `net stop`
    /// fallido (rc=2, servicio ya detenido) con `net start` correcto NO se
    /// interpreta como fallo de reinicio.
    #[test]
    fn resultado_wu_no_confunde_stop_con_start() {
        let ya_detenido = ResultadoWu {
            rc_stop: 2,
            rc_start: 0,
            datos: (3usize, 0usize),
        };
        assert!(!fallo_reinicio_wu(&ya_detenido));
        assert_eq!(ya_detenido.datos, (3, 0));

        let sin_reinicio = ResultadoWu::<()> {
            rc_stop: 0,
            rc_start: 1062,
            datos: (),
        };
        assert!(fallo_reinicio_wu(&sin_reinicio));

        let todo_ok = ResultadoWu {
            rc_stop: 0,
            rc_start: 0,
            datos: (1usize, 2usize),
        };
        assert!(!fallo_reinicio_wu(&todo_ok));
    }

    // -------------------------------------------------------------------------
    // v2.2 lote 10: firma Authenticode del inicio (lógica pura + WinTrust)
    // -------------------------------------------------------------------------

    #[test]
    fn extraer_ejecutable_rutas_y_args() {
        // Ruta entrecomillada con argumentos.
        assert_eq!(
            extraer_ejecutable("\"C:\\Program Files\\App\\app.exe\" --flag"),
            Some("C:\\Program Files\\App\\app.exe".to_string())
        );
        // Ruta sin comillas con espacios internos y argumentos.
        assert_eq!(
            extraer_ejecutable("C:\\Program Files\\App\\app.exe --flag"),
            Some("C:\\Program Files\\App\\app.exe".to_string())
        );
        // Ruta directa simple.
        assert_eq!(
            extraer_ejecutable("C:\\Windows\\System32\\taskkill.exe"),
            Some("C:\\Windows\\System32\\taskkill.exe".to_string())
        );
        // DLL/SYS/MSI también son verificables.
        assert_eq!(
            extraer_ejecutable("C:\\Windows\\System32\\drivers\\x.sys"),
            Some("C:\\Windows\\System32\\drivers\\x.sys".to_string())
        );
        assert_eq!(
            extraer_ejecutable("\"C:\\Instaladores\\setup.MSI\" /quiet"),
            Some("C:\\Instaladores\\setup.MSI".to_string())
        );
    }

    #[test]
    fn extraer_ejecutable_no_pe_devuelve_none() {
        // Scripts y comandos no verificables.
        assert_eq!(extraer_ejecutable(""), None);
        assert_eq!(extraer_ejecutable("   "), None);
        assert_eq!(extraer_ejecutable("C:\\scripts\\algo.bat"), None);
        assert_eq!(extraer_ejecutable("\"C:\\scripts\\algo.cmd\""), None);
        assert_eq!(
            extraer_ejecutable("wscript.exe C:\\x\\y.vbs"),
            Some("wscript.exe".to_string())
        );
        // Sin extensión ejecutable (aunque exista): None.
        assert_eq!(extraer_ejecutable("cmd /c algo"), None);
        // Comilla de cierre ausente: no hay pareja de comillas → None.
        assert_eq!(extraer_ejecutable("\"C:\\x\\sin_cierre"), None);
    }

    #[test]
    fn extraer_ejecutable_expande_vars_de_entorno() {
        std::env::set_var("DSTFORGE_T10_VAR", "C:\\Windows");
        assert_eq!(
            extraer_ejecutable("%DSTFORGE_T10_VAR%\\System32\\notepad.exe"),
            Some("C:\\Windows\\System32\\notepad.exe".to_string())
        );
        // %SystemRoot% real del equipo de pruebas.
        if let Ok(system_root) = std::env::var("SystemRoot") {
            let esperado = format!("{system_root}\\System32\\cmd.exe");
            assert_eq!(
                extraer_ejecutable("%SystemRoot%\\System32\\cmd.exe"),
                Some(esperado)
            );
        }
        // Variable desconocida: se conserva literal (→ «no verificable» luego).
        assert_eq!(
            extraer_ejecutable("%DSTFORGE_T10_NO_EXISTE%\\x.exe"),
            Some("%DSTFORGE_T10_NO_EXISTE%\\x.exe".to_string())
        );
        std::env::remove_var("DSTFORGE_T10_VAR");
    }

    #[test]
    fn clasificar_estado_wintrust_estados() {
        assert_eq!(clasificar_estado_wintrust(0), "valida");
        assert_eq!(clasificar_estado_wintrust(TRUST_E_NOSIGNATURE), "sin_firma");
        // Cualquier otro error: firma alterada, cadena no confiable…
        assert_eq!(
            clasificar_estado_wintrust(0x800B_010Au32 as i32),
            "invalida"
        );
        assert_eq!(clasificar_estado_wintrust(-2147080461), "invalida");
    }

    /// v2.2 lote 10: integración local con WinTrust (solo Windows, sin red).
    #[cfg(windows)]
    #[test]
    fn verificar_firma_ruta_inexistente_y_archivo_sin_firma() {
        // Ruta inexistente → «no verificable», sin tocar WinTrust.
        let (estado, editor) =
            verificar_firma_archivo("C:\\ruta\\que\\no\\existe_dstforge_t10.exe");
        assert_eq!(estado, "no_verificable");
        assert!(editor.is_none());

        // PE temporal sin firmar → TRUST_E_NOSIGNATURE → «sin_firma».
        // Se copia el propio binario de pruebas (un PE real producido por el
        // linker MSVC, sin firma Authenticode incrustada) al temp_dir para
        // no depender de ningún archivo del sistema. Nota medida: un archivo
        // de texto plano devuelve ERROR_BAD_FORMAT (0x800B0003 → «invalida»),
        // no TRUST_E_NOSIGNATURE; por eso la prueba debe usar un PE de verdad.
        let dir = std::env::temp_dir().join("dstforge_t10_firma");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ruta = dir.join("sin_firma.exe");
        std::fs::copy(std::env::current_exe().unwrap(), &ruta).unwrap();
        let (estado, editor) = verificar_firma_archivo(&ruta.to_string_lossy());
        assert_eq!(estado, "sin_firma", "un PE sin firma debe dar «sin_firma»");
        assert!(editor.is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// v2.2 lote 10 (auditoría del editor): ejecutables firmados del propio
    /// sistema. `cmd.exe` debe dar «valida»; al menos un candidato debe tener
    /// firma INCRUSTADA y devolver un editor no vacío (git.exe / explorer.exe
    // lo llevan; `msiexec.exe` puede estar solo firmado de catálogo → editor
    // None, comportamiento documentado).
    #[cfg(windows)]
    #[test]
    fn verificar_firma_editor_de_exe_firmado() {
        let cmd = expande_vars_entorno("%SystemRoot%\\System32\\cmd.exe");
        if std::path::Path::new(&cmd).is_file() {
            let (estado, _editor) = verificar_firma_archivo(&cmd);
            assert_eq!(estado, "valida", "cmd.exe debe dar «valida»");
        }
        let candidatos = [
            "%ProgramFiles%\\Git\\cmd\\git.exe",
            "%SystemRoot%\\explorer.exe",
            "%SystemRoot%\\System32\\msiexec.exe",
        ];
        let mut validos = 0usize;
        let mut con_editor = 0usize;
        for candidato in candidatos {
            let ruta = expande_vars_entorno(candidato);
            if !std::path::Path::new(&ruta).is_file() {
                continue;
            }
            let (estado, editor) = verificar_firma_archivo(&ruta);
            assert_eq!(estado, "valida", "{ruta} debe dar «valida»");
            validos += 1;
            if let Some(editor) = editor {
                assert!(
                    !editor.trim().is_empty(),
                    "{ruta}: el editor devuelto no debe estar vacío"
                );
                con_editor += 1;
            }
        }
        assert!(validos >= 1, "debe existir al menos un candidato firmado");
        assert!(
            con_editor >= 1,
            "al menos un candidato debe tener firma incrustada con editor"
        );
    }

    #[test]
    fn resolver_objetivos_lnk_vacio_e_inexistente() {
        assert!(resolver_objetivos_lnk(&[]).is_empty());
        let inexistente = vec!["C:\\ruta\\que\\no\\existe_dstforge_lote2.lnk".to_string()];
        assert!(resolver_objetivos_lnk(&inexistente).is_empty());
    }
}
