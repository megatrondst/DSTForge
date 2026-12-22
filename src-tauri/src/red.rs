//! DSTForge v2.0.0 — Bloque 3A: información de red, Wi-Fi, benchmark de DNS,
//! puertos abiertos, IP pública, estabilidad (ping) y tracert seguro
//! (`GET /api/red/info|wifi|dns|puertos|ip_publica|estabilidad` y
//! `POST /api/red/tracert`).
//!
//! Réplica en Rust de `core/red.py`:
//!
//!   * `info`  -> `_red_info_powershell` (Get-NetAdapter + Resolve-DnsInfo)
//!                con respaldo de `ipconfig /all` + `netsh ... show config`.
//!   * `wifi`  -> `netsh wlan show interfaces` parseado tolerante es/en.
//!   * `dns`   -> benchmark de resoluciones reales por UDP:53 (consulta DNS
//!                RFC 1035 tipo A contra www.google.com) para los DNS del
//!                sistema + los 4 públicos (Cloudflare, Google, Quad9,
//!                OpenDNS) + uno personalizado opcional validado estrictamente.
//!   * `puertos` -> `Get-NetTCPConnection` (Listen primero, luego por puerto).
//!   * `ip_publica` -> `Invoke-RestMethod` contra api.ipify.org con timeout
//!                corto (3 s); nunca da error HTTP 500: ante fallo devuelve
//!                `{ok:false, ip:null, error}`.
//!   * `estabilidad` -> `ping -n N -w timeout*1000 -4 host` con parseo
//!                tolerante es/en (`tiempo=`/`time=`) + jitter.
//!   * `tracert` -> validación ESTRICTA del host sobre el texto crudo (sin
//!                espacios/caracteres de control, ≤253, no empieza por «-»,
//!                solo ASCII hostname/IPv4/IPv6) y `tracert -d -h 12 -w 1000`
//!                con el host como argumento aislado (sin `cmd /C`).

use crate::api_common;
use serde_json::{json, Value};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::str::FromStr;
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Helper de procesos: (rc, stdout, stderr) CONSERVANDO stdout aunque rc != 0
// ---------------------------------------------------------------------------

/// Ejecuta `programa` con `args` sin ventana (CREATE_NO_WINDOW = 0x08000000) y
/// devuelve `(código, stdout, stderr)` conservando SIEMPRE la salida incluso
/// cuando el proceso termina con código != 0 (semántica de `_run` de AAL:
/// ipconfig/ping/tracert devuelven salida útil junto a rc ≠ 0). Ante fallo de
/// spawn devuelve `(1, "", mensaje)`. Mata el proceso si excede `timeout`.
/// (v2.2 I1: el bucle de sondeo vive en `api_common::ejecutar_con_sondeo`.)
fn ejecutar_proceso(programa: &str, args: &[&str], timeout: Duration) -> (i32, String, String) {
    use std::process::Command;

    let mut cmd = Command::new(programa);
    cmd.args(args).stdin(std::process::Stdio::null());
    let salida = crate::api_common::ejecutar_con_sondeo(&mut cmd, timeout, None);

    if let Some(e) = salida.fallo {
        return (1, String::new(), format!("No se pudo ejecutar {programa}: {e}"));
    }
    if salida.agotado {
        return (
            -1,
            String::new(),
            format!("{programa} excedió el tiempo máximo ({:?})", timeout.as_secs()),
        );
    }
    (salida.codigo, salida.stdout, salida.stderr)
}

/// Variante pública del helper para que winsat.rs ejecute «winsat formal»
/// con la misma semántica (CREATE_NO_WINDOW, salida conservada, timeout).
pub(crate) fn ejecutar_proceso_publico(programa: &str, args: &[&str], timeout: Duration) -> (i32, String, String) {
    ejecutar_proceso(programa, args, timeout)
}

/// Ejecuta PowerShell con un script (sin ventana, salida conservada).
fn ps_proceso(script: &str, timeout: Duration) -> (i32, String, String) {
    ejecutar_proceso(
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

// ---------------------------------------------------------------------------
// Helpers de parsing compartidos
// ---------------------------------------------------------------------------

/// Extrae el primer número no negativo de `texto` (para «123 ms» y variantes).
fn primer_numero(texto: &str) -> Option<f64> {
    let mut numero = String::new();
    let mut visto_punto = false;
    for c in texto.chars() {
        if c.is_ascii_digit() {
            numero.push(c);
        } else if c == '.' && !visto_punto && !numero.is_empty() {
            // Acepta «3.5» pero no inicia con «.» ni duplica el punto.
            numero.push(c);
            visto_punto = true;
        } else if !numero.is_empty() {
            break;
        }
    }
    if numero.is_empty() {
        return None;
    }
    numero.parse::<f64>().ok()
}

/// Versión entera de `primer_numero` (para «Sent = 4», canal, etc.).
fn primer_entero(texto: &str) -> Option<i64> {
    primer_numero(texto).map(|v| v as i64)
}

/// ¿`clave` empieza la línea `linea` ignorando espacios? (prefijo de ipconfig)
fn empieza_linea(linea: &str, clave: &str) -> bool {
    linea.trim_start().to_lowercase().starts_with(clave)
}

/// Valor tras el primer «:» de una línea de ipconfig (vacío si no hay).
fn valor_de_linea(linea: &str) -> String {
    match linea.find(':') {
        Some(i) => linea[i + 1..].trim().to_string(),
        None => String::new(),
    }
}

// ---------------------------------------------------------------------------
// /api/red/info — Get-NetAdapter + respaldo ipconfig
// ---------------------------------------------------------------------------

/// Estructura base de `info` (equivalente a `_info_vacia`, líneas 75-81):
/// cadenas en blanco (nunca null), `dns` siempre lista y `dns_dhcp` booleano.
fn info_vacia() -> Value {
    json!({
        "nombre": "", "descripcion": "", "indice": null, "velocidad": "",
        "ip": "", "mascara": "", "gateway": "", "dns": [], "dns_dhcp": false,
        "dns_origen": "", "error": null, "adaptador": "", "ipv4": "", "estado": "",
        "admin": false,
    })
}

/// Script PowerShell principal de info de red (equivalente a
/// `_red_info_ps`, líneas 130-157 de core/red.py): emite UN único objeto
/// JSON con claves NAME/DESC/INDEX/SPEED/IP/MASK/GW/DNS/DHCP que
/// `info_desde_ps` convierte al contrato snake_case.
fn script_info_red() -> String {
    [
        "$ErrorActionPreference='SilentlyContinue';",
        "$a=Get-NetAdapter | Where-Object {$_.Status -eq 'Up'} | Sort-Object -Property LinkSpeed -Descending | Select-Object -First 1;",
        "if(-not $a){Write-Output '{}';exit 0};",
        "$r=Get-NetRoute -InterfaceIndex $a.ifIndex -AddressFamily IPv4 | Where-Object {$_.DestinationPrefix -eq '0.0.0.0/0'} | Sort-Object -Property RouteMetric | Select-Object -First 1;",
        "$i=Get-NetIPAddress -InterfaceIndex $a.ifIndex -AddressFamily IPv4 | Where-Object {$_.IPAddress -notlike '169.254.*'} | Select-Object -First 1;",
        "$d=Get-DnsClientServerAddress -InterfaceIndex $a.ifIndex -AddressFamily IPv4;",
        "$h=(Get-NetIPInterface -InterfaceIndex $a.ifIndex -AddressFamily IPv4 | Select-Object -First 1).Dhcp;",
        "$o=[ordered]@{NAME=[string]$a.Name;DESC=[string]$a.InterfaceDescription;INDEX=[int]$a.ifIndex;SPEED=[string]$a.LinkSpeed;IP=[string]$i.IPAddress;MASK=[int]$i.PrefixLength;GW=[string]$r.NextHop;DNS=@($d.ServerAddresses | Where-Object {$_} | ForEach-Object {[string]$_});DHCP=[string]([bool]$h)};",
        "$o | ConvertTo-Json -Depth 3 -Compress",
    ]
    .join("")
}

/// Convierte el objeto PS (claves NAME/DESC/...) al contrato snake_case,
/// incluida la máscara de prefijo (/24 -> 255.255.255.0) y el DNS filtrado a
/// IPv4 válidas (equivalente a `_red_info_ps`, líneas 165-196). `None` si el
/// adaptador no tiene nombre (PowerShell devolvió «{}» o nada útil).
fn info_desde_ps(datos: &Value) -> Option<Value> {
    let texto = |clave: &str| -> String {
        datos
            .get(clave)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    if texto("NAME").is_empty() {
        return None;
    }
    let mut info = info_vacia();
    info["nombre"] = json!(texto("NAME"));
    info["descripcion"] = json!(texto("DESC"));
    info["velocidad"] = json!(texto("SPEED"));
    // Índice: entero o null.
    match datos.get("INDEX").and_then(Value::as_i64) {
        Some(n) => info["indice"] = json!(n),
        None => info["indice"] = Value::Null,
    }
    let ip = texto("IP");
    info["ip"] = json!(if api_common::es_ipv4(&ip) { ip } else { String::new() });
    let gw = texto("GW");
    info["gateway"] = json!(if api_common::es_ipv4(&gw) { gw } else { String::new() });
    // DNS: cadena única o lista, filtrada a IPv4 válidas.
    let mut dns: Vec<String> = Vec::new();
    match datos.get("DNS") {
        Some(Value::String(s)) => {
            let t = s.trim();
            if api_common::es_ipv4(t) {
                dns.push(t.to_string());
            }
        }
        Some(Value::Array(lista)) => {
            for d in lista {
                let t = d.as_str().unwrap_or("").trim().to_string();
                if api_common::es_ipv4(&t) {
                    dns.push(t);
                }
            }
        }
        _ => {}
    }
    info["dns"] = json!(dns);
    // Origen del DNS: el adaptador obtiene la configuración por DHCP
    // (Get-NetIPInterface.Dhcp) o tiene servidores fijados manualmente.
    let dhcp = texto("DHCP").to_lowercase();
    info["dns_dhcp"] = json!(matches!(dhcp.as_str(), "true" | "1" | "yes" | "verdadero"));
    // Máscara: prefijo en bits -> notación de puntos (AAL líneas 187-195).
    if let Some(bits) = datos.get("MASK").and_then(Value::as_i64) {
        if (1..=32).contains(&bits) {
            let mascara = ((u32::MAX << (32 - bits as u32)) & u32::MAX).to_be_bytes();
            info["mascara"] = json!(format!("{}.{}.{}.{}", mascara[0], mascara[1], mascara[2], mascara[3]));
        }
    }
    Some(info)
}

/// Parseo del respaldo `ipconfig /all` (equivalente a
/// `_red_info_ipconfig`, líneas 199-333): tolerante al idioma (prefijos
/// es/en), descarta adaptadores sin IPv4, guarda máscara/gateway POR BLOQUE.
fn info_red_ipconfig() -> Value {
    let mut info = info_vacia();
    let (rc, out, _err) = ejecutar_proceso("ipconfig", &["/all"], Duration::from_secs(45));
    if rc != 0 && out.trim().is_empty() {
        info["error"] = json!("ipconfig /all no devolvió información");
        return info;
    }
    let texto = out.replace('\r', "\n");

    let mut nombre: Option<String> = None;
    let mut descripcion: Option<String> = None;
    let mut ip: Option<String> = None;
    let mut mascara: Option<String> = None;
    let mut gateway: Option<String> = None;
    let mut dns: Vec<String> = Vec::new();
    let mut dns_dhcp: Option<bool> = None;
    let mut adaptadores: Vec<Value> = Vec::new();

    // Cierra el bloque actual (solo si trajo IPv4 asignada) y empieza otro.
    let cerrar = |nombre: &mut Option<String>,
                  descripcion: &mut Option<String>,
                  ip: &mut Option<String>,
                  mascara: &mut Option<String>,
                  gateway: &mut Option<String>,
                  dns: &mut Vec<String>,
                  dns_dhcp: &mut Option<bool>,
                  adaptadores: &mut Vec<Value>| {
        if let (Some(n), Some(i)) = (nombre.take(), ip.take()) {
            adaptadores.push(json!({
                "nombre": n,
                "descripcion": descripcion.take().unwrap_or_default(),
                "ip": i,
                "mascara": mascara.take(),
                "gateway": gateway.take(),
                "dns": std::mem::take(dns),
                "dns_dhcp": dns_dhcp.take().unwrap_or(false),
            }));
        } else {
            // Bloque sin IPv4: se descartan máscara/gateway/DNS para que no
            // se filtren al siguiente adaptador.
            *mascara = None;
            *gateway = None;
            dns.clear();
            *dns_dhcp = None;
            descripcion.take();
        }
    };

    for linea in texto.lines() {
        if empieza_linea(linea, "adaptador") || empieza_linea(linea, "adapter") {
            cerrar(
                &mut nombre,
                &mut descripcion,
                &mut ip,
                &mut mascara,
                &mut gateway,
                &mut dns,
                &mut dns_dhcp,
                &mut adaptadores,
            );
            let v = valor_de_linea(linea);
            if !v.is_empty() {
                nombre = Some(v);
            }
        } else if empieza_linea(linea, "descripción") || empieza_linea(linea, "description") {
            let v = valor_de_linea(linea);
            if !v.is_empty() {
                descripcion = Some(v);
            }
        } else if empieza_linea(linea, "dirección ipv4") || empieza_linea(linea, "ipv4 address") {
            let v = valor_de_linea(linea);
            if !v.is_empty() && !v.starts_with("169.254.") {
                ip = Some(v);
            }
        } else if empieza_linea(linea, "máscara") || empieza_linea(linea, "subnet mask") {
            let v = valor_de_linea(linea);
            if !v.is_empty() && v != "0.0.0.0" {
                mascara = Some(v);
            }
        } else if empieza_linea(linea, "puerta de enlace") || empieza_linea(linea, "default gateway") {
            let v = valor_de_linea(linea);
            if !v.is_empty() && v != "0.0.0.0" && !v.starts_with("fe80") {
                gateway = Some(v);
            }
        } else if empieza_linea(linea, "servidores dns") || empieza_linea(linea, "dns servers") {
            for parte in valor_de_linea(linea).split([';', ',']) {
                let p = parte.trim();
                if !p.is_empty() && api_common::es_ipv4(p) {
                    dns.push(p.to_string());
                }
            }
        } else if empieza_linea(linea, "dhcp habilitado") || empieza_linea(linea, "dhcp enabled") {
            let v = valor_de_linea(linea).to_lowercase();
            dns_dhcp = Some(v.contains("sí") || v.contains("si") || v.contains("yes") || v.contains("true"));
        }
    }
    cerrar(
        &mut nombre,
        &mut descripcion,
        &mut ip,
        &mut mascara,
        &mut gateway,
        &mut dns,
        &mut dns_dhcp,
        &mut adaptadores,
    );

    // netsh interface ip show config: añade el índice de interfaz por nombre.
    let (rc_ns, out_ns, _e) = ejecutar_proceso(
        "netsh",
        &["interface", "ip", "show", "config"],
        Duration::from_secs(30),
    );
    let mut indices: Vec<(String, String)> = Vec::new(); // (nombre normalizado, índice)
    if rc_ns == 0 {
        let mut actual: Option<String> = None;
        for linea in out_ns.replace('\r', "\n").lines() {
            let t = linea.trim();
            if let Some(resto) = t.strip_prefix("Configuración para") {
                actual = Some(resto.rsplit("interface").next().unwrap_or(resto).trim().to_string());
            } else if let Some(resto) = t.strip_prefix("Configuration for") {
                actual = Some(resto.rsplit("interface").next().unwrap_or(resto).trim().to_string());
            }
            if let (Some(nombre), true) = (&actual, t.starts_with("Interfaz") || t.starts_with("Interface")) {
                if let Some(n) = primer_entero(&valor_de_linea(t)) {
                    indices.push((nombre.to_lowercase(), n.to_string()));
                }
            }
        }
    }

    // El adaptador «principal» es el primero con IPv4 pública (la asignada).
    let elegido = adaptadores
        .iter()
        .find(|a| {
            a["ip"]
                .as_str()
                .map(|i| i.starts_with("169.254.") == false)
                .unwrap_or(false)
        })
        .or_else(|| adaptadores.first());
    if let Some(a) = elegido {
        info["nombre"] = a["nombre"].clone();
        info["descripcion"] = a["descripcion"].clone();
        info["ip"] = a["ip"].clone();
        info["mascara"] = a["mascara"].clone();
        info["gateway"] = a["gateway"].clone();
        info["dns"] = a["dns"].clone();
        info["dns_dhcp"] = json!(a["dns_dhcp"]);
        info["adaptador"] = json!(a["nombre"].clone());
        info["ipv4"] = a["ip"].clone();
        if let Some((_, idx)) = indices.iter().find(|(n, _)| *n == info["nombre"].as_str().unwrap_or("").to_lowercase()) {
            info["indice"] = json!(idx.parse::<i64>().ok());
        }
    } else {
        info["error"] = json!("No se encontró ningún adaptador con IPv4 asignada");
    }
    info
}

/// Modo DNS a partir de la salida cruda de `netsh interface ip show
/// dnsservers`: `Some(false)` = estático con servidores, `Some(true)` =
/// DHCP, `None` = indeterminado.
///
/// Etiquetas de bloque (es/en, en minúsculas; AAL
/// `_parsear_bloques_dnsservers` las detecta; la lista de servidores es
/// compartida). Prioridad de AAL `_modo_dns_bloque`: etiqueta estática CON
/// servidores > etiqueta DHCP > etiqueta estática sin servidores > IPs sueltas
/// (estático) > indeterminado.
///
/// IMP-13: en español las etiquetas llevan tilde («Estática»,
/// «Estáticamente»), y «estatic» no casa con «estática»: se comprueban las
/// dos formas, con y sin tilde.
fn modo_dns_desde_netsh(texto: &str) -> Option<bool> {
    let mut static_label = false;
    let mut dhcp_label = false;
    let mut servidores: Vec<String> = Vec::new();
    for linea in texto.replace('\r', "\n").lines() {
        let bruta = linea.trim();
        if bruta.is_empty() {
            continue;
        }
        let baja = bruta.to_lowercase();
        // «Register with which suffix» / «Registrarse con qué sufijo»:
        // irrelevante para el origen.
        if baja.starts_with("register") || baja.starts_with("registrarse") {
            continue;
        }
        let mut etiqueta = false;
        if baja.contains("static")
            || baja.contains("estatic")
            || baja.contains("estátic")
            || baja.contains("estática")
        {
            static_label = true;
            etiqueta = true;
        } else if baja.contains("dhcp") {
            dhcp_label = true;
            etiqueta = true;
        }
        // El valor puede ir en la misma línea (tras el primer «:») o en
        // líneas de continuación sangradas (IP suelta).
        let valor = if etiqueta {
            bruta.split_once(':').map(|(_, v)| v).unwrap_or(bruta)
        } else {
            bruta
        };
        for parte in valor.split_whitespace().flat_map(|p| p.split(',')) {
            let p = parte.trim();
            if api_common::es_ipv4(p) && !servidores.iter().any(|s| s == p) {
                servidores.push(p.to_string());
            }
        }
    }
    if static_label && !servidores.is_empty() {
        Some(false) // estático con servidores -> dns_dhcp = false
    } else if dhcp_label {
        Some(true)
    } else if static_label {
        None // estático sin servidores: indeterminado
    } else if !servidores.is_empty() {
        Some(false)
    } else {
        None
    }
}

/// Aplica la corrección de origen DNS sobre una `info` cruda (netsh
/// dnsservers, equivalente a `_corregir_origen_dns`).
fn corregir_origen_dns(info: &mut Value) {
    let Some(adaptador) = info.get("nombre").and_then(Value::as_str) else {
        return;
    };
    let (rc, out, _err) = ejecutar_proceso(
        "netsh",
        &[
            "interface",
            "ip",
            "show",
            "dnsservers",
            &format!("name={adaptador}"),
        ],
        Duration::from_secs(30),
    );
    if rc != 0 || out.trim().is_empty() {
        return;
    }
    let modo = modo_dns_desde_netsh(&out);
    // Sobrescribe dns_origen/dns_dhcp con el origen REAL de netsh
    // («Estático (manual)» / «DHCP»); ante indeterminado se conserva la
    // heurística de normalizar_info_red. Nunca lanza.
    match modo {
        Some(false) => {
            info["dns_dhcp"] = json!(false);
            info["dns_origen"] = json!("Estático (manual)");
        }
        Some(true) => {
            info["dns_dhcp"] = json!(true);
            info["dns_origen"] = json!("DHCP");
        }
        None => {}
    }
}

/// Normaliza la salida de Get-NetAdapter/respaldo al contrato del frontend
/// (equivalente a `_normalizar_info_red`, líneas 336-388).
fn normalizar_info_red(info: Value) -> Value {
    // AAL `_normalizar_info_red` (líneas 336-388): se parte de la estructura
    // COMPLETA en blanco y se copian encima las claves presentes, de modo que
    // el contrato siempre trae el mismo conjunto de claves.
    let mut base = info_vacia();
    if let Some(obj) = info.as_object() {
        for (clave, valor) in obj {
            base[clave.clone()] = valor.clone();
        }
    }
    // nombre/ip: cadenas sin espacios extremos; adaptador/ipv4 son los
    // canónicos que consume la pestaña «Red».
    let texto = |v: &Value| -> String { v.as_str().unwrap_or("").trim().to_string() };
    let nombre = texto(&base["nombre"]);
    let ip = texto(&base["ip"]);
    base["nombre"] = json!(nombre);
    base["ip"] = json!(ip);
    base["adaptador"] = json!(nombre);
    base["ipv4"] = json!(if api_common::es_ipv4(&ip) { ip.clone() } else { String::new() });
    // gateway: sólo IPv4 válida.
    let gw = texto(&base["gateway"]);
    base["gateway"] = json!(if api_common::es_ipv4(&gw) { gw } else { String::new() });
    // dns: siempre lista (cadena única o array) de IPv4 válidas, nunca None.
    let mut dns: Vec<String> = Vec::new();
    match base["dns"].clone() {
        Value::String(s) => {
            let t = s.trim();
            if api_common::es_ipv4(t) {
                dns.push(t.to_string());
            }
        }
        Value::Array(lista) => {
            for d in &lista {
                let t = d.as_str().unwrap_or("").trim().to_string();
                if api_common::es_ipv4(&t) {
                    dns.push(t);
                }
            }
        }
        _ => {}
    }
    base["dns"] = json!(dns);
    // Origen del DNS: heurística inicial a partir del modo DHCP y la lista de
    // servidores; `corregir_origen_dns` (netsh) la sobrescribe después con el
    // origen REAL («Estático (manual)» / «DHCP»).
    let dhcp = base["dns_dhcp"].as_bool().unwrap_or(false);
    base["dns_dhcp"] = json!(dhcp);
    base["dns_origen"] = json!(if dhcp {
        "DHCP"
    } else if !dns.is_empty() {
        "Estático"
    } else {
        ""
    });
    // estado/admin.
    let estado = texto(&base["estado"]);
    base["estado"] = json!(estado);
    let admin = base["admin"].as_bool().unwrap_or(false);
    base["admin"] = json!(admin);
    base
}

/// `GET /api/red/info` (nunca 500: ante fallo devuelve `error` dentro de ok).
pub fn info_red() -> Value {
    // 1) PowerShell (fuente preferente; AAL `_red_info_ps`).
    let (rc, out, _err) = ps_proceso(&script_info_red(), Duration::from_secs(45));
    let mut info: Option<Value> = None;
    if rc == 0 {
        if let Some(v) = crate::api_common::extraer_json_lista(out.trim()) {
            if v.is_object() {
                info = info_desde_ps(&v);
            }
        }
    }
    // 2) Respaldo `ipconfig /all` + netsh (AAL `_red_info_ipconfig`).
    let sin_datos = match &info {
        Some(i) => {
            i["nombre"].as_str().unwrap_or("").is_empty()
                && i["ip"].as_str().unwrap_or("").is_empty()
        }
        None => true,
    };
    if sin_datos {
        info = Some(info_red_ipconfig());
    }
    let mut info = normalizar_info_red(info.unwrap_or(Value::Null));
    // Adaptador con nombre o IPv4: estado por defecto + admin + corrección
    // del origen DNS vía netsh (AAL líneas 603-607).
    if !info["nombre"].as_str().unwrap_or("").is_empty()
        || !info["ipv4"].as_str().unwrap_or("").is_empty()
    {
        if info["estado"].as_str().unwrap_or("").is_empty() {
            info["estado"] = json!(if !info["ipv4"].as_str().unwrap_or("").is_empty() {
                "Conectado"
            } else {
                "Desconectado"
            });
        }
        info["admin"] = json!(crate::config::es_admin());
        corregir_origen_dns(&mut info);
        return info;
    }
    // Ni PowerShell ni ipconfig dieron nada (AAL líneas 609-614).
    let mut vacia = normalizar_info_red(Value::Null);
    vacia["estado"] = json!("Desconocido");
    vacia["admin"] = json!(crate::config::es_admin());
    vacia["error"] = json!(
        "No se pudo leer la configuración de red (PowerShell y ipconfig sin resultado)"
    );
    vacia
}

/// Handler de `GET /api/red/info`.
pub async fn api_info() -> axum::response::Response {
    let mut resultado = match api_common::bloqueante(info_red).await {
        Ok(v) => v,
        Err(e) => {
            let mut info = info_vacia();
            info["error"] = json!(format!("No se pudo consultar la red: {e}"));
            info
        }
    };
    if let Some(obj) = resultado.as_object_mut() {
        obj.insert("admin".to_string(), json!(crate::config::es_admin()));
    }
    // v2.0.x: «admin» también en la RAÍZ de la respuesta: el frontend
    // (cargarRedInfo) lee r.admin y, al estar antes solo dentro de info,
    // siempre lo daba por false y mostraba un aviso de privilegios erróneo
    // estando DSTForge elevado.
    api_common::json_resp(json!({
        "ok": true,
        "admin": crate::config::es_admin(),
        // Alias canónico: el frontend (y los tests) pueden leer es_admin en la
        // raíz igual que en /api/info.
        "es_admin": crate::config::es_admin(),
        "info": resultado
    }))
}

// ---------------------------------------------------------------------------
// /api/red/wifi
// ---------------------------------------------------------------------------

/// Parsea `netsh wlan show interfaces` (es/en) al contrato del frontend.
/// Sin adaptador/conexión -> `{conectado:false}`.
fn wifi_info() -> Value {
    let (rc, out, _err) = ejecutar_proceso(
        "netsh",
        &["wlan", "show", "interfaces"],
        Duration::from_secs(30),
    );
    if rc != 0 || out.trim().is_empty() {
        return json!({ "conectado": false });
    }
    let texto = out.replace('\r', "\n");

    let mut ssid: Option<String> = None;
    let mut estado: Option<String> = None;
    let mut senal: Option<f64> = None;
    let mut canal: Option<String> = None;
    let mut rx: Option<f64> = None;
    let mut tx: Option<f64> = None;

    for linea in texto.lines() {
        let t = linea.trim();
        let baja = t.to_lowercase();
        let valor = valor_de_linea(t);
        if baja.starts_with("ssid") || baja.starts_with("nombre de la sesión") || baja.starts_with("name of session") {
            if !valor.is_empty() && !valor.starts_with("BSSID") {
                ssid = Some(valor);
            }
        } else if baja.starts_with("estado") || baja.starts_with("state") {
            estado = Some(valor);
        } else if baja.starts_with("señal") || baja.starts_with("signal") {
            senal = primer_numero(&valor);
        } else if baja.starts_with("canal") || baja.starts_with("channel") {
            canal = Some(valor);
        } else if baja.starts_with("velocidad de recepción") || baja.starts_with("receive rate") {
            rx = primer_numero(&valor);
        } else if baja.starts_with("velocidad de envío") || baja.starts_with("transmit rate") {
            tx = primer_numero(&valor);
        }
    }

    let conectado = estado
        .as_deref()
        .map(|e| {
            let baja = e.to_lowercase();
            baja.contains("conectad") || baja.contains("connected")
        })
        .unwrap_or(false);
    if !conectado || ssid.is_none() {
        return json!({ "conectado": false });
    }
    // Banda: el número de canal decide la banda (heurística estable del
    // frontend; 2.4 GHz: 1-14, 5 GHz: 36+, desconocido -> null).
    let canal_num = canal.as_deref().and_then(primer_entero);
    let banda = banda_por_canal(canal_num);
    json!({
        "conectado": true,
        "ssid": ssid,
        "senal_pct": senal,
        "banda": banda,
        "canal": canal,
        "velocidad_rx_mbps": rx,
        "velocidad_tx_mbps": tx,
    })
}

/// Banda aproximada a partir del número de canal (2.4 GHz: 1-14; 5 GHz: 36+;
/// 6 GHz: 1+ con prefijos específicos — heurística estable del frontend).
fn banda_por_canal(canal: Option<i64>) -> Option<String> {
    match canal {
        Some(c) if c <= 14 => Some("2.4 GHz".to_string()),
        Some(c) if c >= 36 => Some("5 GHz".to_string()),
        _ => None,
    }
}

/// Handler de `GET /api/red/wifi`.
pub async fn api_wifi() -> axum::response::Response {
    let wifi = match api_common::bloqueante(wifi_info).await {
        Ok(v) => v,
        Err(_) => json!({ "conectado": false }),
    };
    api_common::json_resp(json!({ "ok": true, "wifi": wifi }))
}

// ---------------------------------------------------------------------------
// /api/red/dns — benchmark de resoluciones DNS reales (UDP:53, RFC 1035)
// ---------------------------------------------------------------------------

/// DNS públicos del benchmark (equivalente a DNS_PUBLICOS de core/red.py).
const DNS_PUBLICOS: [(&str, &str); 4] = [
    ("Cloudflare", "1.1.1.1"),
    ("Google", "8.8.8.8"),
    ("Quad9", "9.9.9.9"),
    ("OpenDNS", "208.67.222.222"),
];

/// Host de prueba del benchmark (equivalente a HOST_BENCHMARK).
const HOST_BENCHMARK: &str = "www.google.com";

/// Número de rondas del benchmark (equivalente a RONDAS).
const RONDAS: usize = 3;

/// Construye una consulta DNS RFC 1035 (tipo A) para `host` con ID `id`.
fn consulta_dns(id: u16, host: &str) -> Vec<u8> {
    let mut q = Vec::with_capacity(64);
    q.extend_from_slice(&id.to_be_bytes());
    q.extend_from_slice(&[0x01, 0x00]); // flags: estándar iterativo
    q.extend_from_slice(&[0x00, 0x01]); // QDCOUNT = 1
    // ANCOUNT = NSCOUNT = ARCOUNT = 0 (3 contadores u16 = 6 bytes; el
    // encabezado RFC 1035 mide 12 bytes).
    q.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    for etiqueta in host.split('.') {
        q.push(etiqueta.len() as u8);
        q.extend_from_slice(etiqueta.as_bytes());
    }
    q.push(0);
    q.extend_from_slice(&[0x00, 0x01]); // QTYPE = A
    q.extend_from_slice(&[0x00, 0x01]); // QCLASS = IN
    q
}

/// Resuelve `host` contra el DNS `dns` por UDP:53 con timeout. Devuelve los
/// milisegundos de la consulta (con 1 decimal, como AAL `round(ms, 1)`) o
/// None ante cualquier fallo (sin pánico).
fn resolver_con(dns: &str, host: &str, id: u16, timeout: Duration) -> Option<f64> {
    use std::net::UdpSocket;
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.set_read_timeout(Some(timeout)).ok()?;
    socket.set_write_timeout(Some(timeout)).ok()?;
    let consulta = consulta_dns(id, host);
    let inicio = Instant::now();
    socket
        .send_to(&consulta, format!("{dns}:53"))
        .ok()?;
    let mut buf = [0u8; 512];
    let (_n, origen) = socket.recv_from(&mut buf).ok()?;
    // El origen debe ser el propio servidor consultado (evita falsos positivos
    // de caches locales/proxies).
    if origen.ip().to_string() != dns {
        return None;
    }
    // ID eco + respuesta con QR=1.
    if buf.len() < 12 || u16::from_be_bytes([buf[0], buf[1]]) != id || buf[2] & 0x80 == 0 {
        return None;
    }
    Some((inicio.elapsed().as_secs_f64() * 10000.0).round() / 10.0)
}

/// Benchmark de DNS (equivalente a `_benchmark_dns`, líneas 676-747): los 4
/// DNS públicos + el DNS del sistema (primero del adaptador activo, si no se
/// mide ya) + el personalizado opcional, en rondas intercaladas con rotación;
/// ordenadas por promedio ascendente, la más rápida lleva `rapido: true`. Los
/// servidores sin ninguna muestra se listan al final con `promedio: null`
/// (nunca se omiten, como en AAL).
fn benchmark_dns(dns_personalizado: Option<&str>) -> Value {
    // DNS del sistema: primer DNS del adaptador activo (AAL
    // `_dns_actual_sistema`); cadena vacía si no hay ninguno.
    let info = info_red();
    let dns_sistema = info
        .get("dns")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    // Lista de candidatos: públicos primero, después el del sistema (si no se
    // está midiendo ya) y al final el personalizado (si tampoco se mide ya).
    let mut servidores: Vec<(String, String)> = DNS_PUBLICOS
        .iter()
        .map(|(n, ip)| (n.to_string(), ip.to_string()))
        .collect();
    if !dns_sistema.is_empty() && !servidores.iter().any(|(_, ip)| *ip == dns_sistema) {
        servidores.push(("DNS del sistema".to_string(), dns_sistema.clone()));
    }
    if let Some(p) = dns_personalizado {
        if !servidores.iter().any(|(_, ip)| ip == p) {
            servidores.push(("Personalizado".to_string(), p.to_string()));
        }
    }

    // Rondas intercaladas: en cada ronda se empieza por otro servidor
    // (rotación, como AAL) para repartir el estado de la red.
    let mut latencias: Vec<Vec<f64>> = servidores.iter().map(|_| Vec::new()).collect();
    let mut errores = vec![0usize; servidores.len()];
    for ronda in 0..RONDAS {
        for i in 0..servidores.len() {
            let (_, ip) = &servidores[(i + ronda) % servidores.len()];
            let id = (ronda as u16) * 16 + i as u16 + 1;
            match resolver_con(ip, HOST_BENCHMARK, id, Duration::from_secs(3)) {
                Some(ms) => latencias[i].push(ms),
                None => errores[i] += 1,
            }
        }
    }

    let mut resultados: Vec<Value> = Vec::new();
    for (((nombre, ip), lat), err) in servidores.into_iter().zip(latencias).zip(errores) {
        let mut lat = lat;
        lat.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        if lat.is_empty() {
            // Sin muestras válidas: se lista al final con promedio null.
            resultados.push(json!({
                "nombre": nombre, "dns": ip,
                "promedio": null, "min": null, "max": null,
                "muestras": 0, "errores": err,
            }));
        } else {
            let promedio = lat.iter().sum::<f64>() / lat.len() as f64;
            resultados.push(json!({
                "nombre": nombre, "dns": ip,
                "promedio": (promedio * 10.0).round() / 10.0,
                "min": (lat[0] * 10.0).round() / 10.0,
                "max": (lat[lat.len() - 1] * 10.0).round() / 10.0,
                "muestras": lat.len(), "errores": err,
            }));
        }
    }
    // Orden: promedios válidos ascendentes; los null al final.
    resultados.sort_by(|a, b| {
        let pa = a["promedio"].as_f64();
        let pb = b["promedio"].as_f64();
        pa.is_none()
            .cmp(&pb.is_none())
            .then_with(|| {
                pa.unwrap_or(f64::MAX)
                    .partial_cmp(&pb.unwrap_or(f64::MAX))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });
    if let Some(mejor) = resultados.first_mut() {
        if mejor["promedio"].is_number() {
            mejor["rapido"] = json!(true);
        }
    }
    json!({
        "rondas": RONDAS,
        "host": HOST_BENCHMARK,
        "adaptador": info.get("nombre").and_then(Value::as_str).unwrap_or(""),
        "dns_sistema": dns_sistema,
        "resultados": resultados,
    })
}

/// Validación ESTRICTA canónica de IPv4 para `dns_personalizado` (a diferencia
/// de `api_common::es_ipv4`, que tolera ceros a la izquierda): exactamente 4
/// octetos decimales 0..255 sin ceros sobrantes ni texto extra.
fn ipv4_canonico(texto: &str) -> bool {
    let partes: Vec<&str> = texto.split('.').collect();
    if partes.len() != 4 {
        return false;
    }
    for p in partes {
        if p.is_empty() || p.len() > 3 || !p.chars().all(|c| c.is_ascii_digit()) {
            return false;
        }
        if p.len() > 1 && p.starts_with('0') {
            return false; // cero a la izquierda: no canónico.
        }
        match p.parse::<u8>() {
            Ok(_) => {}
            Err(_) => return false,
        }
    }
    texto.parse::<Ipv4Addr>().is_ok()
}

/// Handler de `GET /api/red/dns` (query opcional `dns=IP`).
pub async fn api_dns(axum::extract::RawQuery(query): axum::extract::RawQuery) -> axum::response::Response {
    let params = api_common::parse_query(query.as_deref());
    let mut personalizado: Option<String> = None;
    if let Some(valor) = params.get("dns") {
        let v = valor.trim();
        if v.is_empty() {
            // Parámetro presente pero vacío: se ignora.
        } else if ipv4_canonico(v) {
            personalizado = Some(v.to_string());
        } else {
            return api_common::json_error(
                400,
                &format!("El DNS personalizado «{v}» no es una dirección IPv4 válida"),
            );
        }
    }
    let personalizado_clon = personalizado.clone();
    let benchmark = match api_common::bloqueante(move || benchmark_dns(personalizado_clon.as_deref())).await
    {
        Ok(v) => v,
        Err(e) => json!({ "error": format!("No se pudo ejecutar el benchmark: {e}") }),
    };
    api_common::json_resp(json!({ "ok": true, "benchmark": benchmark }))
}

// ---------------------------------------------------------------------------
// /api/red/puertos
// ---------------------------------------------------------------------------

/// Script PowerShell de conexiones TCP (equivalente a líneas 849-871 de
/// core/red.py).
fn script_puertos() -> String {
    [
        "$ErrorActionPreference='SilentlyContinue';",
        "$c=@(Get-NetTCPConnection | Where-Object { $_.State -ne 'Bound' });",
        "$r=@();",
        "foreach($x in $c){",
        "$p=Get-Process -Id $x.OwningProcess -ErrorAction SilentlyContinue;",
        "$o=[ordered]@{ estado=[string]$x.State; direccion_local=[string]$x.LocalAddress; puerto_local=[int]$x.LocalPort; puerto_remoto=[int]$x.RemotePort; direccion_remota=[string]$x.RemoteAddress; pid=[int]$x.OwningProcess; proceso=$(if($p){[string]$p.ProcessName}else{$null}) };",
        "$r+=$o};",
        "ConvertTo-Json -InputObject $r -Depth 3 -Compress",
    ]
    .join("")
}

/// Datos públicos de conexiones TCP por proceso (los usan el handler HTTP y
/// el reporte de diagnóstico). Nunca lanza: ante fallo devuelve
/// `{ok:false, conexiones:[], total:0, escuchando:0, error}`.
pub fn datos_puertos() -> Value {
    match api_common::ps_ejecutar(&script_puertos(), Duration::from_secs(90)) {
        Ok(out) => {
            let datos = crate::api_common::extraer_json_lista(out.trim());
            let crudos = crate::api_common::a_lista(datos.as_ref());
            let mut conexiones: Vec<Value> = crudos
                .into_iter()
                .map(|mut c| {
                    // Proceso vacío -> «Sistema» (pid 0/4) o «Desconocido».
                    let nombre = c
                        .get("proceso")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let nombre = match nombre {
                        Some(n) => n,
                        None => {
                            let pid = c.get("pid").and_then(Value::as_i64).unwrap_or(-1);
                            if pid == 0 || pid == 4 {
                                "Sistema".to_string()
                            } else {
                                "Desconocido".to_string()
                            }
                        }
                    };
                    c["proceso"] = json!(nombre);
                    c
                })
                .collect();
            // Listen primero; luego por puerto local ascendente.
            conexiones.sort_by(|a, b| {
                let estado_a = a["estado"].as_str().unwrap_or("");
                let estado_b = b["estado"].as_str().unwrap_or("");
                let listen_a = estado_a.eq_ignore_ascii_case("Listen");
                let listen_b = estado_b.eq_ignore_ascii_case("Listen");
                listen_b
                    .cmp(&listen_a)
                    .then_with(|| {
                        a["puerto_local"]
                            .as_i64()
                            .unwrap_or(0)
                            .cmp(&b["puerto_local"].as_i64().unwrap_or(0))
                    })
            });
            let total = conexiones.len();
            json!({
                "ok": true,
                "conexiones": conexiones,
                "total": total,
                "escuchando": conexiones.iter()
                    .filter(|c| c["estado"].as_str().unwrap_or("").eq_ignore_ascii_case("Listen"))
                    .count(),
            })
        }
        Err(e) => json!({
            "ok": false, "conexiones": [], "total": 0, "escuchando": 0,
            "error": format!("No se pudo consultar las conexiones: {e}"),
        }),
    }
}

/// Handler de `GET /api/red/puertos`.
pub async fn api_puertos() -> axum::response::Response {
    let datos = api_common::bloqueante(datos_puertos)
        .await
        .unwrap_or_else(|e| {
            json!({
                "ok": false, "conexiones": [], "total": 0, "escuchando": 0,
                "error": format!("No se pudo consultar las conexiones: {e}"),
            })
        });
    api_common::json_resp(datos)
}

// ---------------------------------------------------------------------------
// /api/red/ip_publica (nunca 500)
// ---------------------------------------------------------------------------

/// Datos públicos de la IP del equipo vía api.ipify.org (los usan el handler
/// HTTP y el reporte de diagnóstico). Síncrono y a prueba de fallos: ante
/// cualquier problema devuelve `{ok:false, ip:null, error}` (nunca lanza).
pub fn obtener_ip_publica() -> Value {
    let script = "$ErrorActionPreference='Stop'; try { $r=Invoke-RestMethod -Uri 'https://api.ipify.org?format=json' -TimeoutSec 3; $r.ip } catch { throw $_ }";
    let (rc, out, err) = ps_proceso(script, Duration::from_secs(8));
    if rc == 0 {
        let ip = out.trim().to_string();
        if api_common::es_ipv4(&ip) {
            json!({ "ok": true, "ip": ip })
        } else {
            json!({ "ok": false, "ip": null, "error": format!("Respuesta inesperada de ipify: {ip}") })
        }
    } else if !err.trim().is_empty() {
        json!({ "ok": false, "ip": null, "error": err.trim().to_string() })
    } else {
        json!({ "ok": false, "ip": null, "error": "No se pudo obtener la IP pública" })
    }
}

/// Handler de `GET /api/red/ip_publica`: api.ipify.org con timeout 3 s; ante
/// cualquier fallo `{ok:false, ip:null, error}` (nunca error HTTP).
pub async fn api_ip_publica() -> axum::response::Response {
    let resultado = api_common::bloqueante(obtener_ip_publica)
        .await
        .unwrap_or_else(|e| json!({ "ok": false, "ip": null, "error": e }));
    api_common::json_resp(resultado)
}

// ---------------------------------------------------------------------------
// /api/red/estabilidad (ping)
// ---------------------------------------------------------------------------

/// Extrae el RTT de una línea de respuesta de ping («tiempo=1 ms»,
/// «time<1 ms», «time=1.23 ms»). None si la línea no es una respuesta.
/// Se busca el patrón «tiempo»/«time» explícitamente: la línea también lleva
/// «bytes=32» y ése NO es el RTT.
fn rtt_de_linea(linea: &str) -> Option<f64> {
    let baja = linea.to_lowercase();
    // Patrones en orden: «tiempo» antes que «time» (los dos cubren «=» y «<»;
    // «time<=» contiene «time<» y se captura igual).
    for patron in ["tiempo=", "tiempo<", "time=", "time<"] {
        if let Some(pos) = baja.find(patron) {
            // tras el «=» o «<» viene el número (los «time<1 ms» usan 1 como cota).
            return primer_numero(&linea[pos + patron.len()..]);
        }
    }
    None
}

/// Número tras «clave ... = N» en la línea (case-insensitive).
fn numero_tras_clave(linea: &str, clave: &str) -> Option<i64> {
    let baja = linea.to_lowercase();
    let pos = baja.find(clave)?;
    let resto = &linea[pos + clave.len()..];
    let eq = resto.find('=')?;
    primer_entero(&resto[eq + 1..])
}

/// Extrae «Enviados/Sent = N» y «Recibidos/Received = N» del resumen (es/en).
fn resumen_ping(out: &str) -> Option<(i64, i64)> {
    let mut enviados: Option<i64> = None;
    let mut recibidos: Option<i64> = None;
    for linea in out.replace('\r', "\n").lines() {
        if enviados.is_none() {
            for clave in ["enviados", "sent"] {
                if let Some(n) = numero_tras_clave(linea, clave) {
                    enviados = Some(n);
                    break;
                }
            }
        }
        if recibidos.is_none() {
            for clave in ["recibidos", "received"] {
                if let Some(n) = numero_tras_clave(linea, clave) {
                    recibidos = Some(n);
                    break;
                }
            }
        }
    }
    match (enviados, recibidos) {
        (Some(e), Some(r)) => Some((e, r)),
        _ => None,
    }
}

/// Medición de estabilidad (BLOQUEANTE): `ping -n` + estadísticas (promedio,
/// min, max, jitter y pérdida). Devuelve el objeto `estabilidad`.
///
/// IMP-12: es trabajo bloqueante (el `ping` puede tardar decenas de
/// segundos), así que el handler lo ejecuta dentro de
/// `api_common::bloqueante` y no en el hilo del runtime de Tokio.
fn medir_estabilidad(host: String, n: i64, timeout_ms: i64) -> Value {
    let timeout_seg = (timeout_ms / 1000).max(1);
    let (_rc, out, _err) = ejecutar_proceso(
        "ping",
        &[
            "-n",
            &n.to_string(),
            "-w",
            &(timeout_ms.max(1000)).to_string(),
            "-4",
            &host,
        ],
        Duration::from_secs((n * timeout_seg + 10) as u64),
    );
    let mut rtts: Vec<f64> = Vec::new();
    for linea in out.replace('\r', "\n").lines() {
        if let Some(ms) = rtt_de_linea(linea) {
            rtts.push(ms);
        }
    }
    let (enviados, recibidos) = resumen_ping(&out).unwrap_or((n, rtts.len() as i64));
    let perdidos = (enviados - recibidos).max(0);
    let perdida = if enviados > 0 {
        ((perdidos as f64) / (enviados as f64) * 1000.0).round() / 10.0
    } else {
        0.0
    };
    let mut estabilidad = json!({
        "host": host,
        "pings": n,
        "recibidos": recibidos,
        "perdidos": perdidos,
        "promedio": Value::Null,
        "min": Value::Null,
        "max": Value::Null,
        "jitter": Value::Null,
        "perdida": perdida,
    });
    if rtts.is_empty() {
        // Ping fallido (host inalcanzable, firewall...): error amable, sin 500.
        estabilidad["error"] = json!("No se recibió ninguna respuesta del host");
        return estabilidad;
    }
    let promedio = rtts.iter().sum::<f64>() / rtts.len() as f64;
    let min = rtts.iter().cloned().fold(f64::INFINITY, f64::min);
    let max = rtts.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    // Jitter: media de |RTT_i - RTT_{i-1}|.
    let jitter = if rtts.len() >= 2 {
        let suma: f64 = rtts.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
        suma / (rtts.len() - 1) as f64
    } else {
        0.0
    };
    estabilidad["promedio"] = json!((promedio * 100.0).round() / 100.0);
    estabilidad["min"] = json!((min * 100.0).round() / 100.0);
    estabilidad["max"] = json!((max * 100.0).round() / 100.0);
    estabilidad["jitter"] = json!((jitter * 100.0).round() / 100.0);
    estabilidad
}

/// `GET /api/red/estabilidad?host=8.8.8.8&n=10&timeout=2` (equivalente a
/// `medir_estabilidad`, líneas 750-801).
pub async fn api_estabilidad(axum::extract::RawQuery(query): axum::extract::RawQuery) -> axum::response::Response {
    let params = api_common::parse_query(query.as_deref());
    let host = params.get("host").map(String::as_str).unwrap_or("").trim().to_string();
    let n = params
        .get("n")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(10)
        .clamp(4, 60);
    let timeout_ms = params
        .get("timeout")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(2000)
        .clamp(500, 10000);

    // Host simple (nombre/IPv4/IPv6 sin caracteres raros): se pasa como
    // argumento aislado, nunca por shell.
    if host.is_empty() || !host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == ':' || c == '_') {
        return api_common::json_resp(json!({
            "ok": true,
            "estabilidad": { "host": host, "error": "Host no válido para el ping" },
        }));
    }

    // IMP-12: el ping se ejecuta en el hilo de bloqueo (spawn_blocking), no
    // bloqueando el worker de Tokio que atiende el runtime.
    let host_error = host.clone();
    let estabilidad =
        match api_common::bloqueante(move || medir_estabilidad(host, n, timeout_ms)).await {
            Ok(valor) => valor,
            Err(e) => json!({
                "host": host_error,
                "error": format!("No se pudo medir la estabilidad: {e}"),
            }),
        };
    api_common::json_resp(json!({ "ok": true, "estabilidad": estabilidad }))
}

// ---------------------------------------------------------------------------
// /api/red/tracert (POST, validación estricta del host)
// ---------------------------------------------------------------------------

/// Valida el destino de tracert de forma ESTRICTA sobre el texto crudo
/// (equivalente a `_es_host_seguro`, líneas 1020-1050): no vacío, ≤253, sin
/// espacios ni caracteres de control en BRUTO, no empieza por «-»; IPv6 solo
/// si es literal IPv6 real, cadenas hechas sólo de dígitos y puntos deben ser
/// IPv4 canónica (octetos ≤255), y el resto debe ser hostname ASCII con
/// etiquetas alfanuméricas y guiones internos.
fn es_host_seguro(texto: &str) -> Result<(), String> {
    // El mensaje de error replica AAL: «Host no válido para tracert: <crudo[:120]>».
    let invalido = || {
        let crudo: String = texto.chars().take(120).collect();
        format!("Host no válido para tracert: {crudo}")
    };
    if texto.trim().is_empty() || texto.len() > 253 {
        return Err(invalido());
    }
    // Espacios y caracteres de control en BRUTO (aunque strip() los quite).
    if texto
        .chars()
        .any(|c| c.is_whitespace() || (c as u32) < 0x20 || c == '\u{7f}')
    {
        return Err(invalido());
    }
    let host = texto.trim();
    if host.starts_with('-') {
        return Err(invalido());
    }
    // IPv6: solo se acepta un literal IPv6 real (inet_pton; sin zone-id).
    if host.contains(':') {
        if Ipv6Addr::from_str(host).is_ok() {
            return Ok(());
        }
        return Err(invalido());
    }
    // IPv4 punteada: ^\d{1,3}(\.\d{1,3}){3}$ con octetos 0..255.
    let solo_digitos_puntos = host.chars().all(|c| c.is_ascii_digit() || c == '.');
    if solo_digitos_puntos {
        let grupos: Vec<&str> = host.split('.').collect();
        if grupos.len() == 4
            && grupos.iter().all(|g| {
                !g.is_empty()
                    && g.len() <= 3
                    && g.chars().all(|c| c.is_ascii_digit())
                    && g.parse::<u8>().is_ok()
            })
        {
            return Ok(());
        }
        // Sólo dígitos y puntos sin ser IPv4 canónica: rechazo.
        return Err(invalido());
    }
    // Hostname ASCII: ^[A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?
    // (\.[A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?)*$ — sin guiones bajos.
    let valida_etiqueta = |e: &str| -> bool {
        if e.is_empty() || e.len() > 63 {
            return false;
        }
        let b = e.as_bytes();
        b[0].is_ascii_alphanumeric()
            && b[b.len() - 1].is_ascii_alphanumeric()
            && b.iter()
                .all(|c| c.is_ascii_alphanumeric() || *c == b'-')
    };
    let etiquetas: Vec<&str> = host.split('.').collect();
    if etiquetas.is_empty() || !etiquetas.iter().all(|e| valida_etiqueta(e)) {
        return Err(invalido());
    }
    Ok(())
}

/// `POST /api/red/tracert`: traza corta `tracert -d -h 12 -w 1000` con el host
/// validado estrictamente y pasado como argumento aislado (sin `cmd /C`).
pub async fn api_tracert(
    axum::extract::State(estado): axum::extract::State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: axum::http::HeaderMap,
    body: String,
) -> axum::response::Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let cuerpo = api_common::cuerpo_json(&body);
    let host = cuerpo
        .get("host")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if let Err(mensaje) = es_host_seguro(&host) {
        return api_common::json_resp_codigo(400, json!({ "error": mensaje }));
    }
    // Saltos máximos 12; timeout total = saltos * 5 + 20 s.
    let saltos: i64 = 12;
    let timeout = Duration::from_secs((saltos * 5 + 20) as u64);
    let host_ejecucion = host.clone();
    let (rc, out, err) = api_common::bloqueante(move || {
        ejecutar_proceso(
            "tracert",
            &["-d", "-h", "12", "-w", "1000", &host_ejecucion],
            timeout,
        )
    })
    .await
    .unwrap_or((1, String::new(), "No se pudo ejecutar tracert".to_string()));

    // Salida truncada a 4000 caracteres (la UI muestra las últimas líneas);
    // el error también se trunca (300).
    let mut salida = out.replace('\r', "\n");
    if salida.chars().count() > 4000 {
        let corte: String = salida.chars().skip(salida.chars().count() - 4000).collect();
        salida = corte;
    }
    let mut error = err.trim().to_string();
    if error.chars().count() > 300 {
        error = error.chars().take(300).collect();
    }
    let ok = rc == 0;
    api_common::json_resp(json!({
        "ok": ok,
        "host": host,
        "salida": salida.trim(),
        "error": if error.is_empty() { Value::Null } else { json!(error) },
    }))
}

// ---------------------------------------------------------------------------
// Pruebas
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Bloque 3C: limpieza rápida de red + DNS estático/DHCP
// (POST /api/red/accion, /api/red/dns_aplicar, /api/red/dns_restaurar)
// ---------------------------------------------------------------------------

/// Comandos de limpieza rápida de red (nombre interno -> descripción),
/// equivalente a `RED_ACCIONES` de core/red.py.
pub fn red_acciones() -> Vec<(&'static str, &'static str)> {
    vec![
        ("flushdns", "Limpiar caché DNS (ipconfig /flushdns)"),
        ("renovar_ip", "Liberar y renovar IP (ipconfig /release y /renew)"),
        ("winsock", "Restablecer catálogo Winsock (netsh winsock reset)"),
    ]
}

/// Descripción de una acción de red, o None si no se reconoce.
fn accion_etiqueta(accion: &str) -> Option<&'static str> {
    red_acciones()
        .into_iter()
        .find(|(nombre, _)| *nombre == accion)
        .map(|(_, etiqueta)| etiqueta)
}

/// Audita una acción de red en dstforge_log.txt (nunca lanza), equivalente a
/// `_log_red` de core/red.py: cabecera `=== Red <marca> — <título>
/// (<ADMIN|usuario estándar>) ===` + una línea por cada línea con contenido
/// del detalle (trim, máx. 400 caracteres).
fn log_red(titulo: &str, detalle: Option<&str>) {
    let marca = api_common::marca_local();
    let privilegio = if crate::config::es_admin() {
        "ADMIN"
    } else {
        "usuario estándar"
    };
    let mut lineas = vec![format!("=== Red {marca} — {titulo} ({privilegio}) ===")];
    if let Some(detalle) = detalle {
        for linea in detalle.lines() {
            let recortada = linea.trim();
            if recortada.is_empty() {
                continue;
            }
            let corta: String = recortada.chars().take(400).collect();
            lineas.push(format!("[{marca}] {corta}"));
        }
    }
    api_common::escribir_log(&lineas);
}

/// Trunca a N caracteres por código (equivalente a `texto[:N]` de Python).
fn truncar(texto: &str, max: usize) -> String {
    texto.chars().take(max).collect()
}

/// Primera cadena no vacía (tras trim) entre los candidatos: equivalente a
/// `a.strip() or b.strip() or ...` de Python.
fn primera_salida(candidatos: &[&str]) -> String {
    for c in candidatos {
        let t = c.trim();
        if !t.is_empty() {
            return t.to_string();
        }
    }
    String::new()
}

/// Índice del adaptador activo desde `info_red()` (None si falta o es null).
fn indice_adaptador() -> Option<i64> {
    info_red().get("indice").and_then(Value::as_i64)
}

/// Timeout por defecto de netsh/PowerShell (60 s, como `_run` de utils.py).
const TIMEOUT_RED: Duration = Duration::from_secs(60);

/// Aplica uno o dos DNS estáticos al adaptador (netsh, con respaldo PS),
/// equivalente a `_aplicar_dns` de core/red.py. `dns` es el primario
/// (obligatorio, IPv4 válida) y `dns2` el secundario opcional (también
/// validado). En la rama netsh el primario se fija con `set dns ... static`
/// y, si existe secundario, se AGREGA después con `add dns ... index=2` (sin
/// pisar el primario); el respaldo PowerShell usa -ServerAddresses @('p','s').
/// Devuelve (ok, mensaje). Requiere privilegios de administrador.
fn aplicar_dns(dns: &str, nombre: &str, dns2: &str) -> (bool, String) {
    let dns = dns.trim();
    if !api_common::es_ipv4(dns) {
        return (false, format!("Dirección DNS no válida: {dns}"));
    }
    let mut dns2 = dns2.trim().to_string();
    if !dns2.is_empty() && !api_common::es_ipv4(&dns2) {
        return (false, format!("Dirección DNS secundaria no válida: {dns2}"));
    }
    if !dns2.is_empty() && dns2 == dns {
        dns2.clear(); // primario y secundario idénticos: se aplica solo uno
    }

    let mut servidores = vec![dns.to_string()];
    if !dns2.is_empty() {
        servidores.push(dns2.clone());
    }
    let etiqueta = servidores.join(" / ");

    let nombre = nombre.trim();
    if !nombre.is_empty() {
        let (rc, _, _) = ejecutar_proceso(
            "netsh",
            &[
                "interface", "ip", "set", "dns",
                &format!("name={nombre}"), "static", dns,
            ],
            TIMEOUT_RED,
        );
        let mut rc = rc;
        if rc == 0 && !dns2.is_empty() {
            // Secundario: se AGREGA por índice (index=2) para no pisar el
            // primario recién fijado.
            rc = ejecutar_proceso(
                "netsh",
                &[
                    "interface", "ip", "add", "dns",
                    &format!("name={nombre}"), &dns2, "index=2",
                ],
                TIMEOUT_RED,
            )
            .0;
        }
        if rc == 0 {
            return (true, format!("DNS {etiqueta} aplicado a «{nombre}»."));
        }
        // El nombre puede contener caracteres problemáticos: se reintenta por
        // índice del adaptador activo.
        if let Some(idx) = indice_adaptador() {
            let (rc_idx, _, _) = ejecutar_proceso(
                "netsh",
                &[
                    "interface", "ip", "set", "dns",
                    &format!("name={idx}"), "static", dns,
                ],
                TIMEOUT_RED,
            );
            let mut rc_idx = rc_idx;
            if rc_idx == 0 && !dns2.is_empty() {
                rc_idx = ejecutar_proceso(
                    "netsh",
                    &[
                        "interface", "ip", "add", "dns",
                        &format!("name={idx}"), &dns2, "index=2",
                    ],
                    TIMEOUT_RED,
                )
                .0;
            }
            if rc_idx == 0 {
                return (true, format!("DNS {etiqueta} aplicado al adaptador activo."));
            }
        }
    }

    // Respaldo: PowerShell Set-DnsClientServerAddress (acepta el índice).
    let Some(idx) = indice_adaptador() else {
        return (false, "No se detectó el adaptador de red activo.".to_string());
    };
    let lista: Vec<String> = servidores.iter().map(|s| format!("'{s}'")).collect();
    let script = format!(
        "Set-DnsClientServerAddress -InterfaceIndex {} -ServerAddresses @({}) -ErrorAction Stop",
        idx,
        lista.join(", ")
    );
    let (rc, out, err) = ps_proceso(&script, TIMEOUT_RED);
    if rc == 0 {
        return (true, format!("DNS {etiqueta} aplicado al adaptador activo."));
    }
    let base = primera_salida(&[&err, &out]);
    let base = if base.is_empty() {
        "netsh/PowerShell devolvieron error".to_string()
    } else {
        base
    };
    (false, truncar(&base, 300))
}

/// Devuelve la configuración DNS a la automática (DHCP), equivalente a
/// `_restaurar_dns` de core/red.py. Flujo limpio: primero netsh (que es quien
/// realmente marca la interfaz como «obtener DNS automáticamente»); como
/// respaldo válido se usa Set-DnsClientServerAddress -ResetServerAddresses
/// (vacía la lista estática de servidores del adaptador).
fn restaurar_dns(nombre: &str) -> (bool, String) {
    let nombre = nombre.trim();
    if !nombre.is_empty() {
        let (rc, _, _) = ejecutar_proceso(
            "netsh",
            &[
                "interface", "ip", "set", "dns",
                &format!("name={nombre}"), "dhcp",
            ],
            TIMEOUT_RED,
        );
        if rc == 0 {
            return (true, format!("DNS automático (DHCP) restaurado en «{nombre}»."));
        }
        if let Some(idx) = indice_adaptador() {
            let (rc_idx, _, _) = ejecutar_proceso(
                "netsh",
                &[
                    "interface", "ip", "set", "dns",
                    &format!("name={idx}"), "dhcp",
                ],
                TIMEOUT_RED,
            );
            if rc_idx == 0 {
                return (true, "DNS automático (DHCP) restaurado.".to_string());
            }
        }
    }

    // Respaldo válido: vaciar la lista estática de servidores del adaptador.
    let Some(idx) = indice_adaptador() else {
        return (false, "No se detectó el adaptador de red activo.".to_string());
    };
    let script = format!(
        "Set-DnsClientServerAddress -InterfaceIndex {} -ResetServerAddresses -ErrorAction Stop",
        idx
    );
    let (rc, out, err) = ps_proceso(&script, TIMEOUT_RED);
    if rc == 0 {
        return (true, "DNS automático (DHCP) restaurado.".to_string());
    }
    let base = primera_salida(&[&err, &out]);
    let base = if base.is_empty() {
        "netsh/PowerShell devolvieron error".to_string()
    } else {
        base
    };
    (false, truncar(&base, 300))
}

/// Ejecuta una acción de limpieza rápida de red, equivalente a `_accion_red`
/// de core/red.py. Devuelve `{ok, mensaje, salida, requiere_reinicio}`:
/// flushdns (30 s), renovar_ip (release 60 s + renew 120 s) y winsock (60 s,
/// requiere reinicio). Acción desconocida -> ok:false con «Acción
/// desconocida: ...» (el handler valida antes contra `red_acciones`).
fn accion_red(accion: &str) -> Value {
    if accion == "flushdns" {
        let (rc, out, err) =
            ejecutar_proceso("ipconfig", &["/flushdns"], Duration::from_secs(30));
        let mensaje = if rc == 0 {
            "Caché DNS vaciada.".to_string()
        } else {
            let base = primera_salida(&[&err, &out]);
            let base = if base.is_empty() {
                "ipconfig /flushdns falló".to_string()
            } else {
                base
            };
            truncar(&base, 300)
        };
        return json!({
            "ok": rc == 0,
            "mensaje": mensaje,
            "salida": truncar(out.trim(), 600),
            "requiere_reinicio": false,
        });
    }
    if accion == "renovar_ip" {
        let (rc1, out1, err1) =
            ejecutar_proceso("ipconfig", &["/release"], Duration::from_secs(60));
        let (rc2, out2, err2) =
            ejecutar_proceso("ipconfig", &["/renew"], Duration::from_secs(120));
        let ok = rc1 == 0 && rc2 == 0;
        let mensaje = if ok {
            "IP liberada y renovada.".to_string()
        } else {
            let base = primera_salida(&[&err2, &err1, &out2]);
            let base = if base.is_empty() {
                "ipconfig /release o /renew fallaron".to_string()
            } else {
                base
            };
            truncar(&base, 300)
        };
        let salida = format!("{out1}\n{out2}");
        return json!({
            "ok": ok,
            "mensaje": mensaje,
            "salida": truncar(salida.trim(), 900),
            "requiere_reinicio": false,
        });
    }
    if accion == "winsock" {
        let (rc, out, err) =
            ejecutar_proceso("netsh", &["winsock", "reset"], Duration::from_secs(60));
        let mensaje = if rc == 0 {
            "Catálogo Winsock restablecido: reinicia el equipo para aplicar los cambios.".to_string()
        } else {
            let base = primera_salida(&[&err, &out]);
            let base = if base.is_empty() {
                "netsh winsock reset falló".to_string()
            } else {
                base
            };
            truncar(&base, 300)
        };
        return json!({
            "ok": rc == 0,
            "mensaje": mensaje,
            "salida": truncar(out.trim(), 600),
            "requiere_reinicio": true,
        });
    }
    // v2.2 lote 7: código + parámetro estructurados (`be_accion_desconocida`).
    json!({
        "ok": false,
        "codigo": "accion_desconocida",
        "params": { "accion": accion },
        "mensaje": format!("Acción desconocida: {accion}"),
        "salida": "",
        "requiere_reinicio": false,
    })
}

/// MEN-02: 403 estructurado con `codigo: "requiere_admin"` para las acciones
/// de red mutantes que necesitan elevación (mismo patrón que
/// `ajustes::api_punto_restauracion`).
fn respuesta_requiere_admin(mensaje: &str) -> axum::response::Response {
    api_common::json_error_codigo(403, "requiere_admin", mensaje)
}

/// `POST /api/red/accion`: limpieza rápida de red (flushdns | renovar_ip |
/// winsock). CSRF validado por `seguridad_post`; acción inválida -> 400 con
/// `{"error": "Acción no válida: ..."}`. Sin administrador -> 403
/// `{codigo: "requiere_admin"}`. Respuesta `{ok, resultado}`.
pub async fn api_accion(
    axum::extract::State(estado): axum::extract::State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: axum::http::HeaderMap,
    body: String,
) -> axum::response::Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let cuerpo = api_common::cuerpo_json(&body);
    let accion = cuerpo
        .get("accion")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let Some(etiqueta) = accion_etiqueta(&accion) else {
        return api_common::json_error(400, &format!("Acción no válida: {accion}"));
    };
    // MEN-02: chequeo temprano (flushdns, renovar_ip y winsock reset
    // necesitan elevación).
    if !crate::config::es_admin() {
        return respuesta_requiere_admin(
            "Las acciones de red requieren privilegios de administrador. Ejecuta DSTForge como administrador.",
        );
    }
    let accion_ejecutar = accion.clone();
    let resultado = api_common::bloqueante(move || accion_red(&accion_ejecutar))
        .await
        .unwrap_or_else(|e| {
            // v2.2 lote 7: código + parámetro estructurados (`be_accion_fallida`).
            json!({
                "ok": false,
                "codigo": "accion_fallida",
                "params": { "detalle": e.to_string() },
                "mensaje": format!("No se pudo ejecutar la acción: {e}"),
                "salida": "",
                "requiere_reinicio": false,
            })
        });
    let ok = resultado.get("ok").and_then(Value::as_bool).unwrap_or(false);
    let mensaje = resultado
        .get("mensaje")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    log_red(etiqueta, Some(&format!("ok={ok} | {mensaje}")));
    api_common::json_resp(json!({ "ok": ok, "resultado": resultado }))
}

/// `POST /api/red/dns_aplicar`: aplica un DNS estático al adaptador activo
/// (requiere admin). Se aceptan `primario`/`dns` (primario obligatorio) y
/// `secundario` opcional; ambos se validan estrictamente como IPv4 antes de
/// tocar el sistema. Respuesta `{ok, mensaje}` (nunca 500 por fallo netsh:
/// el mensaje explica el error).
pub async fn api_dns_aplicar(
    axum::extract::State(estado): axum::extract::State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: axum::http::HeaderMap,
    body: String,
) -> axum::response::Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    // MEN-02: netsh interface ip set dns exige elevación; se comprueba antes
    // de validar/lanzar nada.
    if !crate::config::es_admin() {
        return respuesta_requiere_admin(
            "Aplicar un DNS estático requiere privilegios de administrador. Ejecuta DSTForge como administrador.",
        );
    }
    let cuerpo = api_common::cuerpo_json(&body);
    let texto_campo = |clave: &str| {
        cuerpo
            .get(clave)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    // Python: `str(cuerpo.get("primario") or cuerpo.get("dns") or "")`.
    let primario = texto_campo("primario");
    let dns = if primario.is_empty() {
        texto_campo("dns")
    } else {
        primario
    };
    let dns2 = texto_campo("secundario");
    let nombre = texto_campo("adaptador");
    if !api_common::es_ipv4(&dns) {
        return api_common::json_error(400, &format!("Dirección DNS no válida: {dns}"));
    }
    if !dns2.is_empty() && !api_common::es_ipv4(&dns2) {
        return api_common::json_error(
            400,
            &format!("Dirección DNS secundaria no válida: {dns2}"),
        );
    }
    if nombre.chars().count() > 120 || nombre.contains('"') {
        return api_common::json_error(400, "Nombre de adaptador no válido");
    }
    // El título del log se construye ANTES de mover dns/dns2 al closure.
    let titulo = if dns2.is_empty() {
        format!("Aplicar DNS {dns}")
    } else {
        format!("Aplicar DNS {dns} / {dns2}")
    };
    let (ok, mensaje) = api_common::bloqueante(move || aplicar_dns(&dns, &nombre, &dns2))
        .await
        .unwrap_or((false, "No se pudo aplicar el DNS".to_string()));
    log_red(&titulo, Some(&mensaje));
    api_common::json_resp(json!({ "ok": ok, "mensaje": mensaje }))
}

/// `POST /api/red/dns_restaurar`: devuelve el DNS a la configuración
/// automática (DHCP). Respuesta `{ok, mensaje}` (nunca 500).
pub async fn api_dns_restaurar(
    axum::extract::State(estado): axum::extract::State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: axum::http::HeaderMap,
    body: String,
) -> axum::response::Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    // MEN-02: volver a DHCP también modify el adaptador (netsh) con elevación.
    if !crate::config::es_admin() {
        return respuesta_requiere_admin(
            "Restaurar el DNS requiere privilegios de administrador. Ejecuta DSTForge como administrador.",
        );
    }
    let cuerpo = api_common::cuerpo_json(&body);
    let nombre = cuerpo
        .get("adaptador")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let (ok, mensaje) =
        api_common::bloqueante(move || restaurar_dns(&nombre))
            .await
            .unwrap_or((false, "No se pudo restaurar el DNS".to_string()));
    log_red("Restaurar DNS (DHCP)", Some(&mensaje));
    api_common::json_resp(json!({ "ok": ok, "mensaje": mensaje }))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn host_seguro_acepta_ipv4_ipv6_y_dominios() {
        assert!(es_host_seguro("8.8.8.8").is_ok());
        assert!(es_host_seguro("192.168.1.1").is_ok());
        assert!(es_host_seguro("255.255.255.255").is_ok());
        assert!(es_host_seguro("2001:4860:4860::8888").is_ok());
        assert!(es_host_seguro("::1").is_ok());
        assert!(es_host_seguro("google.com").is_ok());
        assert!(es_host_seguro("www.example.co.uk").is_ok());
        assert!(es_host_seguro("mi-servidor.local").is_ok());
        assert!(es_host_seguro("a-b.c-d.e-f.g").is_ok());
    }

    #[test]
    fn host_seguro_rechaza_flags_espacios_y_metacaracteres() {
        // Flags de tracert disfrazados de host.
        assert!(es_host_seguro("-h").is_err());
        assert!(es_host_seguro("-d").is_err());
        assert!(es_host_seguro("-4 8.8.8.8").is_err());
        // Espacios y caracteres de control.
        assert!(es_host_seguro("8.8.8.8 8.8.4.4").is_err());
        assert!(es_host_seguro("google .com").is_err());
        assert!(es_host_seguro("host\nmalicioso").is_err());
        assert!(es_host_seguro("host\tmalicioso").is_err());
        assert!(es_host_seguro("\u{0}host").is_err());
        // Metacaracteres de shell.
        assert!(es_host_seguro("host&calc").is_err());
        assert!(es_host_seguro("host|calc").is_err());
        assert!(es_host_seguro("host;calc").is_err());
        assert!(es_host_seguro("host`calc`").is_err());
        assert!(es_host_seguro("host$mal").is_err());
        assert!(es_host_seguro("\"host\"").is_err());
        // Vacío y demasiado largo.
        assert!(es_host_seguro("").is_err());
        assert!(es_host_seguro(&"a".repeat(254)).is_err());
        // IPv4 inválida.
        assert!(es_host_seguro("256.1.1.1").is_err());
        assert!(es_host_seguro("1.2.3").is_err());
        // Solo dígitos/puntos sin ser IPv4.
        assert!(es_host_seguro("123").is_err());
        assert!(es_host_seguro("1.2.3.4.5").is_err());
        // IPv6 malformado.
        assert!(es_host_seguro("2001:::1").is_err());
        // Etiquetas con guiones en los bordes o vacías.
        assert!(es_host_seguro("-host.com").is_err());
        assert!(es_host_seguro("host-.com").is_err());
        assert!(es_host_seguro("host..com").is_err());
    }

    #[test]
    fn ipv4_canonico_acepta_solo_direcciones_validas() {
        assert!(ipv4_canonico("1.1.1.1"));
        assert!(ipv4_canonico("208.67.222.222"));
        assert!(ipv4_canonico("0.0.0.0"));
        assert!(!ipv4_canonico("01.1.1.1")); // cero a la izquierda
        assert!(!ipv4_canonico("256.1.1.1"));
        assert!(!ipv4_canonico("1.1.1"));
        assert!(!ipv4_canonico("1.1.1.1.1"));
        assert!(!ipv4_canonico("1.1.1.-1"));
        assert!(!ipv4_canonico("abc"));
        assert!(!ipv4_canonico(""));
        assert!(!ipv4_canonico("1.1.1.1 "));
    }

    #[test]
    fn rtt_extrae_valores_es_en() {
        assert_eq!(rtt_de_linea("Respuesta desde 8.8.8.8: bytes=32 tiempo=14ms TTL=117"), Some(14.0));
        assert_eq!(rtt_de_linea("Reply from 8.8.8.8: bytes=32 time=14ms TTL=117"), Some(14.0));
        assert_eq!(rtt_de_linea("Reply from 1.1.1.1: bytes=32 time<1ms TTL=57"), Some(1.0));
        assert_eq!(rtt_de_linea("Respuesta desde 1.1.1.1: bytes=32 tiempo<1ms TTL=57"), Some(1.0));
        assert_eq!(rtt_de_linea("tiempo=1.23ms"), Some(1.23));
        // Líneas que no son respuestas.
        assert_eq!(rtt_de_linea("Haciendo ping a 8.8.8.8 con 32 bytes de datos:"), None);
        assert_eq!(rtt_de_linea("Estadísticas de ping para 8.8.8.8:"), None);
    }

    #[test]
    fn resumen_ping_extrae_enviados_recibidos() {
        let es = "Estadísticas de ping para 8.8.8.8:\n    Paquetes: Enviados = 4, Recibidos = 4, perdidos = 0 (0% de pérdida),";
        assert_eq!(resumen_ping(es), Some((4, 4)));
        let en = "Ping statistics for 8.8.8.8:\n    Packets: Sent = 4, Received = 3, Lost = 1 (25% loss),";
        assert_eq!(resumen_ping(en), Some((4, 3)));
        assert_eq!(resumen_ping("sin resumen"), None);
    }

    #[test]
    fn consulta_dns_es_una_consulta_rfc1035_valida() {
        let q = consulta_dns(0x1234, "www.google.com");
        // ID eco.
        assert_eq!(u16::from_be_bytes([q[0], q[1]]), 0x1234);
        // QDCOUNT = 1.
        assert_eq!(u16::from_be_bytes([q[4], q[5]]), 1);
        // Primera etiqueta «www» (len 3) tras el contador de preguntas.
        assert_eq!(q[12], 3);
        assert_eq!(&q[13..16], b"www");
        // termina en QTYPE A / QCLASS IN.
        assert_eq!(&q[q.len() - 4..], &[0x00, 0x01, 0x00, 0x01]);
    }

    // -- Bloque 3C: acciones de red y DNS (lógica pura, sin tocar el sistema) --

    #[test]
    fn acciones_de_red_reconocidas() {
        assert!(accion_etiqueta("flushdns").is_some());
        assert!(accion_etiqueta("renovar_ip").is_some());
        assert!(accion_etiqueta("winsock").is_some());
        assert!(accion_etiqueta("otro").is_none());
        assert_eq!(
            accion_etiqueta("flushdns"),
            Some("Limpiar caché DNS (ipconfig /flushdns)")
        );
    }

    #[test]
    fn truncar_y_primera_salida() {
        // Truncado por caracteres (no por bytes): acentos intactos.
        assert_eq!(truncar("hola adios", 4), "hola");
        assert_eq!(truncar("aéíóú", 3), "aéí");
        assert_eq!(truncar("abc", 10), "abc");
        // Primera salida no vacía tras trim (semántica `a or b or c`).
        assert_eq!(primera_salida(&["", "  ", " error real "]), "error real");
        assert_eq!(primera_salida(&["", ""]), "");
        assert_eq!(primera_salida(&["stdout"]), "stdout");
    }

    #[test]
    fn aplicar_dns_rechaza_ipv4_invalida_sin_ejecutar_nada() {
        // Validación previa: devuelve el error sin lanzar netsh (rc != 0
        // imposible aquí porque nunca se ejecuta nada).
        let (ok, mensaje) = aplicar_dns("no-es-ip", "Wi-Fi", "");
        assert!(!ok);
        assert_eq!(mensaje, "Dirección DNS no válida: no-es-ip");
        let (ok, mensaje) = aplicar_dns("1.1.1.1", "Wi-Fi", "256.1.1.1");
        assert!(!ok);
        assert_eq!(mensaje, "Dirección DNS secundaria no válida: 256.1.1.1");
    }

    /// IMP-13: la detección del bloque estático reconoce las etiquetas en
    /// español con tilde («Estática», «Estáticamente»), no solo «estatic».
    #[test]
    fn modo_dns_reconoce_estatico_en_espanol_con_tilde() {
        // Español: «Configuration: Estática» + servidores.
        let estatica = "Configuration:      Estática\nServer 1:        1.1.1.1\nServer 2:        8.8.8.8\r\n";
        assert_eq!(modo_dns_desde_netsh(estatica), Some(false));

        // «Configuración TCP/IP: Estáticamente asignada» (adjetivo con tilde).
        let estaticamente =
            "Configuración TCP/IP: Estáticamente\r\n   Servidores DNS: 9.9.9.9\r\n";
        assert_eq!(modo_dns_desde_netsh(estaticamente), Some(false));

        // Sin tilde («estatic») sigue funcionando.
        assert_eq!(
            modo_dns_desde_netsh("Configuration:    Static\r\n   Server 1: 1.1.1.1\r\n"),
            Some(false)
        );

        // En inglés, «Static» (mayúsculas) -> estático.
        assert_eq!(
            modo_dns_desde_netsh("Configuration:    Static\n   Server 1: 8.8.8.8\r\n"),
            Some(false)
        );

        // DHCP en español e inglés.
        assert_eq!(
            modo_dns_desde_netsh("Configuration:    DHCP\r\n"),
            Some(true)
        );

        // Etiqueta estática sin servidores -> indeterminado.
        assert_eq!(modo_dns_desde_netsh("Configuration:    Estática\r\n"), None);

        // «Registrarse con qué sufijo» no cuenta como etiqueta.
        assert_eq!(
            modo_dns_desde_netsh("Register with which suffix: Primary only\r\n"),
            None
        );
    }

    #[test]
    fn accion_red_desconocida_devuelve_error_limpio() {
        let resultado = accion_red("no_existe");
        assert_eq!(resultado["ok"], json!(false));
        assert_eq!(resultado["mensaje"], json!("Acción desconocida: no_existe"));
        assert_eq!(resultado["salida"], json!(""));
        assert_eq!(resultado["requiere_reinicio"], json!(false));
    }

    #[test]
    fn script_puertos_incluye_direccion_local() {
        let script = script_puertos();
        assert!(script.contains("direccion_local=[string]$x.LocalAddress;"));
        assert!(script.contains("puerto_local=[int]$x.LocalPort;"));
        assert!(script.contains("direccion_remota=[string]$x.RemoteAddress;"));
    }
}