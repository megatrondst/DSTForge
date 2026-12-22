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
    let mut h: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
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
        for i in 0..80 {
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
                .wrapping_add(w[i]);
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
        std::env::var("PROGRAMDATA")
            .unwrap_or_else(|_| "C:\\ProgramData".to_string())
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

/// Subclave PowerShell de una clave Run («HKCU:\Software\...\Run»).
fn ps_ruta_clave(colmena: &str, subclave: &str) -> String {
    format!("{colmena}:\\{subclave}")
}

/// Lee las entradas activas de inicio automático del Registro (nunca lanza):
/// una sola llamada PowerShell con Get-Item/GetValueNames sobre las tres
/// claves Run.
fn listar_inicios_registro() -> Vec<Value> {
    let mut entradas = Vec::new();
    let mut partes = Vec::new();
    for (colmena, subclave, _) in INICIO_CLAVES {
        partes.push(format!(
            "@('{colmena}','{subclave}','{}')",
            escapa_ps(&ps_ruta_clave(colmena, subclave))
        ));
    }
    let script = format!(
        "$ErrorActionPreference='SilentlyContinue';$r=@();\
         $claves=@({});\
         foreach($c in $claves){{\
           $k=Get-Item -Path $c[2] -ErrorAction SilentlyContinue;\
           if(-not $k){{ continue }};\
           foreach($n in @($k.GetValueNames())){{\
             $nombre=[string]$n; if(-not $nombre.Trim()){{ continue }};\
             $v=$k.GetValue($n);\
             $kind=[string]$k.GetValueKind($n);\
             $tipo= if($kind -eq 'String'){{'REG_SZ'}} elseif($kind -eq 'ExpandString'){{'REG_EXPAND_SZ'}} else {{'tipo_'+$kind}};\
             $r+=[pscustomobject]@{{COLMENA=$c[0];SUBCLAVE=$c[1];NAME=$nombre;VALUE=[string]$v;TIPO=$tipo}}\
           }}\
         }};\
         ConvertTo-Json -InputObject $r -Depth 2 -Compress",
        partes.join(",")
    );
    let (_rc, out, _err) = ps_script(&script, Duration::from_secs(60));
    let Some(datos) = extraer_json_lista(out.trim()) else {
        return entradas;
    };
    for obj in a_lista(Some(&datos)) {
        let colmena = obj.get("COLMENA").and_then(Value::as_str).unwrap_or("").to_string();
        let subclave = obj.get("SUBCLAVE").and_then(Value::as_str).unwrap_or("").to_string();
        let nombre = obj.get("NAME").and_then(Value::as_str).unwrap_or("").trim().to_string();
        if nombre.is_empty() {
            continue;
        }
        let requiere_admin = INICIO_CLAVES
            .iter()
            .any(|(c, s, a)| *c == colmena && *s == subclave && *a);
        let id = id_entrada_inicio(&format!("{colmena}|{subclave}|{nombre}"));
        entradas.push(json!({
            "id": id,
            "nombre": nombre,
            "comando": obj.get("VALUE").and_then(Value::as_str).unwrap_or(""),
            "origen": "registro",
            "colmena": colmena,
            "subclave": subclave,
            "tipo": obj.get("TIPO").and_then(Value::as_str).unwrap_or("REG_SZ"),
            "estado": "activo",
            "ambito": if colmena == "HKLM" { "Sistema" } else { "Usuario" },
            "requiere_admin": requiere_admin,
        }));
    }
    entradas
}

/// Resuelve los destinos de archivos .lnk con una sola llamada a PowerShell
/// (COM WScript.Shell). Ante cualquier fallo devuelve el mapa vacío: el
/// comando mostrado pasa a ser la ruta propia del .lnk. Nunca lanza.
fn resolver_objetivos_lnk(rutas: &[String]) -> std::collections::HashMap<String, String> {
    let mut mapa = std::collections::HashMap::new();
    let lnks: Vec<String> = rutas
        .iter()
        .filter(|r| r.to_lowercase().ends_with(".lnk"))
        .cloned()
        .collect();
    if lnks.is_empty() {
        return mapa;
    }
    let partes: Vec<String> = lnks
        .iter()
        .map(|p| format!("'{}'", escapa_ps(p)))
        .collect();
    let script = format!(
        "$ErrorActionPreference='SilentlyContinue';$r=@{{}};\
         $sh=New-Object -ComObject WScript.Shell;\
         foreach($p in @({})){{\
           try{{ $sc=$sh.CreateShortcut([string]$p);\
             if($sc.TargetPath){{ $v=[string]$sc.TargetPath;\
               $a=[string]$sc.Arguments; if($a){{ $v=$v+' '+$a }};\
               $r[[string]$p]=$v }} }}catch{{}} }};\
         if($r.Count -gt 0){{ $r | ConvertTo-Json -Compress }}",
        partes.join(",")
    );
    let (_rc, out, _err) = ps_script(&script, Duration::from_secs(60));
    if out.trim().is_empty() {
        return mapa;
    }
    if let Some(Value::Object(obj)) = extraer_json_lista(out.trim()) {
        for (k, v) in obj {
            mapa.insert(k, v.as_str().unwrap_or_default().to_string());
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
    for (_var, ambito, requiere_admin) in [("APPDATA", "Usuario", false), ("PROGRAMDATA", "Sistema", true)] {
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
            .filter(|(nombre, ruta)| {
                nombre.to_lowercase() != "desktop.ini" && ruta.is_file()
            })
            .collect();
        nombres.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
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
        let comando = objetivos.get(&ruta).cloned().unwrap_or_else(|| ruta.clone());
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
    let usuario_actual = std::env::var("USERNAME")
        .unwrap_or_default()
        .to_lowercase();
    let mut tareas = Vec::new();
    for t in a_lista(Some(&datos)) {
        let ruta_tarea = {
            let v = t.get("PATH").and_then(Value::as_str).unwrap_or("").trim();
            if v.is_empty() { "\\" } else { v }
        }
        .to_string();
        // Doble seguridad: excluir también aquí el núcleo Microsoft.
        let bajo = ruta_tarea.to_lowercase();
        if bajo == "\\microsoft" || bajo.starts_with("\\microsoft\\") {
            continue;
        }
        let nombre = t.get("NAME").and_then(Value::as_str).unwrap_or("").trim().to_string();
        if nombre.is_empty() {
            continue;
        }
        let usuario = t.get("USER").and_then(Value::as_str).unwrap_or("").trim();
        let base_usuario = usuario.rsplit('\\').next().unwrap_or(usuario).to_lowercase();
        let ambito = if !usuario_actual.is_empty() && base_usuario == usuario_actual {
            "Usuario"
        } else {
            "Sistema"
        };
        let estado = if t.get("STATE").and_then(Value::as_str).unwrap_or("").trim().to_lowercase() == "disabled" {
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

/// Lista combinada de TODO el inicio automático de Windows (activas de las
/// tres fuentes + deshabilitadas del respaldo JSON; las tareas NO se
/// duplican desde el respaldo: la lista en vivo ya refleja su estado real).
pub(crate) fn listar_inicios() -> Vec<Value> {
    let mut activas = listar_inicios_registro();
    activas.extend(listar_inicios_carpeta());
    activas.extend(listar_tareas_logon());
    let mut deshabilitadas = Vec::new();
    for e in leer_respaldo_inicio() {
        let origen = e.get("origen").and_then(Value::as_str).unwrap_or("registro");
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
            base["ambito"] = json!(if colmena == "HKLM" { "Sistema" } else { "Usuario" });
            base["requiere_admin"] = json!(e
                .get("requiere_admin")
                .and_then(Value::as_bool)
                .unwrap_or(colmena == "HKLM"));
        }
        deshabilitadas.push(base);
    }
    activas.extend(deshabilitadas);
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
    let origen = e.get("origen").and_then(Value::as_str).unwrap_or("registro");
    if origen == "registro" {
        let colmena = e.get("colmena").and_then(Value::as_str).unwrap_or("").to_uppercase();
        return if colmena == "HKLM" {
            "Sistema".to_string()
        } else {
            "Usuario".to_string()
        };
    }
    e.get("ambito").and_then(Value::as_str).unwrap_or("").to_string()
}

/// Identificador legible de la entrada (para el log de auditoría).
fn resumen_entrada(e: &Value) -> String {
    let origen = e.get("origen").and_then(Value::as_str).unwrap_or("registro");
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
                && e.get("origen").and_then(Value::as_str).unwrap_or("registro") != origen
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

/// Elimina el valor de su clave Run (PowerShell). Devuelve (ok, detalle).
/// Nunca lanza: los fallos de permiso se reportan con el mensaje exacto.
fn deshabilitar_valor_registro(entrada: &Value) -> (bool, String) {
    let colmena = entrada.get("colmena").and_then(Value::as_str).unwrap_or("HKCU");
    let subclave = entrada.get("subclave").and_then(Value::as_str).unwrap_or("");
    let nombre = entrada.get("nombre").and_then(Value::as_str).unwrap_or("");
    if subclave.is_empty() {
        return (
            false,
            format!("No se pudo abrir la clave de Registro {colmena}\\{subclave}"),
        );
    }
    let script = format!(
        "$ErrorActionPreference='Stop';\
         try{{ Remove-ItemProperty -Path '{}' -Name '{}' -ErrorAction Stop; 'OK' }}\
         catch{{ if($_.Exception -is [System.UnauthorizedAccessException] -or $_.Exception -is [System.Security.SecurityException]){{ 'PERMISO' }} else {{ 'FALLO: ' + $_.Exception.Message }} }}",
        escapa_ps(&ps_ruta_clave(colmena, subclave)),
        escapa_ps(nombre)
    );
    let (rc, out, err) = ps_script(&script, Duration::from_secs(60));
    let texto = if rc == 0 { out } else { err };
    let texto = texto.trim().to_string();
    if texto == "OK" {
        return (true, String::new());
    }
    if texto == "PERMISO" {
        return (
            false,
            "Permiso denegado: se requieren privilegios de administrador para deshabilitar entradas del ámbito «Sistema» (HKLM)".to_string(),
        );
    }
    let detalle = if texto.starts_with("FALLO: ") {
        texto.trim_start_matches("FALLO: ").to_string()
    } else if !texto.is_empty() {
        texto
    } else {
        format!("No se pudo eliminar la entrada (código {rc})")
    };
    (false, format!("No se pudo eliminar la entrada: {detalle}"))
}

/// Deshabilita/habilita una tarea programada (Disable/Enable-ScheduledTask
/// con respaldo `schtasks`). Devuelve (ok, detalle). Nunca lanza.
fn cambiar_estado_tarea(ruta_tarea: &str, nombre_tarea: &str, deshabilitar: bool) -> (bool, String) {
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
        return (false, "El archivo ya no existe en la carpeta de inicio".to_string());
    }
    let destino = copia.get("destino").and_then(Value::as_str).unwrap_or("");
    if destino.is_empty() {
        return (false, "El respaldo no indica destino en startup_disabled/".to_string());
    }
    if let Some(padre) = std::path::Path::new(destino).parent() {
        if let Err(e) = std::fs::create_dir_all(padre) {
            return (false, format!("No se pudo crear startup_disabled/: {e}"));
        }
    }
    match mover_archivo(std::path::Path::new(ruta), std::path::Path::new(destino)) {
        Ok(_) => (true, String::new()),
        Err(e) => (false, format!("No se pudo mover el archivo a startup_disabled/: {e}")),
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
        let id_copia = copia.get("id").and_then(Value::as_str).unwrap_or("").to_string();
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
            let id_pref = if id_copia.is_empty() { "inicio" } else { &id_copia };
            let destino = config::ruta_carpeta_startup_disabled()
                .join(format!("{id_pref}_{archivo}"));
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
                copia.get("task_path").and_then(Value::as_str).unwrap_or("\\"),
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
                    ruta_tarea = t.get("task_path").and_then(Value::as_str).unwrap_or("").to_string();
                    nombre_tarea = t.get("nombre").and_then(Value::as_str).unwrap_or("").to_string();
                    break;
                }
            }
        }
        if nombre_tarea.is_empty() {
            return (
                false,
                "Tarea no encontrada (ni en el respaldo ni en el Programador de tareas)".to_string(),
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
            let id_c = c.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            respaldo.retain(|e| e.get("id").and_then(Value::as_str) != Some(id_c.as_str()));
            guardar_respaldo_inicio(&respaldo);
        }
        let marca = api_common::marca_local();
        api_common::escribir_log(&[
            format!("=== Sistema {marca} — Inicio ==="),
            format!(
                "[{marca}] HABILITADO (tarea) | {ruta_tarea}{nombre_tarea} | {comando_copia}"
            ),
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
        let id_c = copia.get("id").and_then(Value::as_str).unwrap_or("").to_string();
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
            format!(
                "[{marca}] HABILITADO (carpeta) | {ruta_original} | {comando_copia}"
            ),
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
    let tipo = match copia.get("tipo").and_then(Value::as_str).unwrap_or("") {
        "REG_EXPAND_SZ" => "ExpandString",
        _ => "String", // REG_SZ y cualquier otro: REG_SZ (flujo histórico)
    };
    if subclave.is_empty() {
        return (
            false,
            format!("No se pudo abrir la clave de Registro {colmena}\\{subclave}"),
        );
    }
    let script = format!(
        "$ErrorActionPreference='Stop';\
         try{{ New-ItemProperty -Path '{}' -Name '{}' -Value '{}' -PropertyType {} -ErrorAction Stop | Out-Null; 'OK' }}\
         catch{{ if($_.Exception -is [System.UnauthorizedAccessException] -or $_.Exception -is [System.Security.SecurityException]){{ 'PERMISO' }} else {{ 'FALLO: ' + $_.Exception.Message }} }}",
        escapa_ps(&ps_ruta_clave(&colmena, &subclave)),
        escapa_ps(&nombre_val),
        escapa_ps(&comando),
        tipo
    );
    let (rc, out, err) = ps_script(&script, Duration::from_secs(60));
    let texto = if rc == 0 { out } else { err };
    let texto = texto.trim().to_string();
    if texto != "OK" {
        if texto == "PERMISO" {
            return (
                false,
                "Permiso denegado: se requieren privilegios de administrador para habilitar entradas del ámbito «Sistema» (HKLM)"
                    .to_string(),
            );
        }
        let detalle = if let Some(d) = texto.strip_prefix("FALLO: ") {
            d.to_string()
        } else if !texto.is_empty() {
            texto
        } else {
            format!("No se pudo restaurar la entrada (código {rc})")
        };
        return (false, format!("No se pudo restaurar la entrada: {detalle}"));
    }

    // Solo se quita del respaldo si la restauración en el Registro fue exitosa.
    let id_c = copia.get("id").and_then(Value::as_str).unwrap_or("").to_string();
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
    ("sfc", &["sfc", "/scannow"], "Comprobación de archivos del sistema (SFC /scannow)"),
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
        &["DISM", "/Online", "/Cleanup-Image", "/StartComponentCleanup"],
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
#[derive(Clone)]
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

impl Default for EstadoMantenimiento {
    fn default() -> Self {
        Self {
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
        }
    }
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
    let activo = estado.get("activo").and_then(Value::as_bool).unwrap_or(false);
    let inicio = estado.get("inicio").and_then(Value::as_f64);
    if activo && inicio.is_some() {
        salida["transcurrida_s"] = json!(redondear_1(ahora_epoch() - inicio.unwrap()));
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
    let (rc, out, err) = crate::red::ejecutar_proceso_publico(
        &argv[0],
        &args_ref,
        Duration::from_secs(3600),
    );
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
        g.error = if error.is_empty() { None } else { Some(error.clone()) };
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
    if rc != 0 {
        if detalle.is_empty() {
            detalle = format!("taskkill devolvió el código {rc}");
        }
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

/// Reinicia el servicio «Audio de Windows» (Audiosrv) vía PowerShell.
/// Reiniciar Audiosrv con -Force también reinicia sus dependientes.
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
    let script = "$ErrorActionPreference='Stop';Restart-Service -Name Audiosrv -Force | Out-Null";
    let (rc, out, err) = ps_script(script, Duration::from_secs(60));
    if rc != 0 {
        let detalle: String = [err.trim(), out.trim()]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or("")
            .to_string();
        let detalle = if detalle.is_empty() {
            format!("PowerShell devolvió el código {rc}")
        } else {
            detalle
        };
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
    let mut mensaje = format!(
        "Caché de iconos limpiada: {eliminados} archivo(s) eliminado(s)"
    );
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
    // Si el servicio ya estaba detenido, `net stop` falla con rc=2: no es fatal.
    // v2.1 (I11): rc=2 = «ya detenido» → se audita como ÉXITO.
    let rc_stop = crate::red::ejecutar_proceso_publico(
        "net",
        &["stop", SERVICIO],
        Duration::from_secs(60),
    )
    .0;
    let estado_stop = if rc_stop == 2 {
        format!("rc={rc_stop} (ya detenido: éxito)")
    } else {
        format!("rc={rc_stop}")
    };
    api_common::escribir_log(&[format!(
        "[{}] WU | net stop {SERVICIO} | {estado_stop}",
        api_common::marca_local()
    )]);
    let resultado = purgar();
    let rc_start = crate::red::ejecutar_proceso_publico(
        "net",
        &["start", SERVICIO],
        Duration::from_secs(60),
    )
    .0;
    api_common::escribir_log(&[format!(
        "[{}] WU | net start {SERVICIO} | rc={rc_start}",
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
    let st_priv = unsafe {
        RtlAdjustPrivilege(
            SE_PROFILE_SINGLE_PROCESS_PRIVILEGE,
            1,
            0,
            &mut habilitado,
        )
    };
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
    let (rc_sfc, out_sfc, err_sfc) = crate::red::ejecutar_proceso_publico(
        "sfc",
        &["/scannow"],
        Duration::from_secs(3600),
    );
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
/// propio «desconocido». Una sola llamada PowerShell con lectura de registro.
fn estado_gaming() -> Value {
    let script = "\
$ErrorActionPreference='SilentlyContinue';\
$p=Get-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\GameBar' -Name AutoGameModeEnabled;\
if($null -ne $p){'hg=OK|'+$p.AutoGameModeEnabled}else{'hg=NOTFOUND'};\
$q=Get-ItemProperty -Path 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\GraphicsDrivers' -Name HwSchMode;\
if($null -ne $q){'hw=OK|'+$q.HwSchMode}else{'hw=NOTFOUND'};\
try{\
$g=Get-CimInstance -Namespace 'root\\Microsoft\\Windows\\DeviceGuard' -ClassName Win32_DeviceGuard;\
if($null -ne $g){\
$srv=($g.SecurityServicesRunning | ForEach-Object { [string]$_ }) -join ',';\
'vg=OK|'+$g.VirtualizationBasedSecurityStatus+'|'+$srv\
}else{'vg=NOTFOUND'}\
}catch{'vg=FALLO'}";
    let (rc, out, _err) = ps_script(script, Duration::from_secs(25));
    let mut hg = json!({ "estado": "desconocido", "valor": Value::Null });
    let mut hw = json!({ "estado": "desconocido", "valor": Value::Null });
    let mut vg = json!({ "estado": "desconocido", "valor": Value::Null, "servicios": Vec::<u32>::new() });
    if rc == 0 {
        for linea in out.lines() {
            let linea = linea.trim();
            if let Some(resto) = linea.strip_prefix("hg=") {
                if let Some(v) = resto.strip_prefix("OK|").and_then(|s| s.trim().parse::<i64>().ok()) {
                    hg = json!({ "estado": if v != 0 { "activado" } else { "desactivado" }, "valor": v });
                }
            } else if let Some(resto) = linea.strip_prefix("hw=") {
                if let Some(v) = resto.strip_prefix("OK|").and_then(|s| s.trim().parse::<i64>().ok()) {
                    // HwSchMode 2 = activado; 1 (o ausente en builds viejos) = desactivado.
                    hw = json!({ "estado": if v == 2 { "activado" } else { "desactivado" }, "valor": v });
                }
            } else if let Some(resto) = linea.strip_prefix("vg=") {
                if let Some(campo) = resto.strip_prefix("OK|") {
                    let partes: Vec<&str> = campo.split('|').collect();
                    let estado_num = partes.first().and_then(|s| s.trim().parse::<i64>().ok()).unwrap_or(-1);
                    let servicios: Vec<u32> = partes
                        .get(1)
                        .map(|s| s.split(',').filter_map(|x| x.trim().parse::<u32>().ok()).collect())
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
    let ok = resultado.get("ok").and_then(Value::as_bool).unwrap_or(false);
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
        Err(e) => api_common::json_error(500, &format!("No se pudo consultar el estado gaming: {e}")),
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
        assert_eq!(
            sha1_hex(b"abc"),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            sha1_hex(b""),
            "da39a3ee5e6b4b0d3255bfef95601890afd80709"
        );
        assert_eq!(
            sha1_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
    }

    #[test]
    fn id_entrada_estable_y_corto() {
        let id = id_entrada_inicio("HKCU|Software\\Microsoft\\Windows\\CurrentVersion\\Run|OneDrive");
        assert_eq!(id.len(), 12);
        assert!(id.chars().all(|c| c.is_ascii_hexdigit()));
        // Estable entre llamadas y sensible al contenido.
        assert_eq!(id, id_entrada_inicio("HKCU|Software\\Microsoft\\Windows\\CurrentVersion\\Run|OneDrive"));
        assert_ne!(id, id_entrada_inicio("HKCU|Software\\Microsoft\\Windows\\CurrentVersion\\Run|Otro"));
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
        let winsxs = MANTENIMIENTO_ACCIONES.iter().find(|a| a.0 == "winsxs").unwrap();
        assert_eq!(
            winsxs.1,
            &["DISM", "/Online", "/Cleanup-Image", "/StartComponentCleanup"][..]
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
}