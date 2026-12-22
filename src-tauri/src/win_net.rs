//! Consultas nativas de red vía Win32 IP Helper API y WinSock
//! (`windows::Win32::NetworkManagement::IpHelper`, `windows::Win32::Networking::WinSock`).
//!
//! Sustituye las consultas PowerShell más lentas y frecuentes de `red.rs`:
//! - `Get-NetTCPConnection` + `Get-Process` -> [`listar_conexiones_tcp`] (`GetExtendedTcpTable`).
//! - `Get-NetAdapter` / `ipconfig /all` / `netsh` -> [`info_adaptador_principal`] (`GetAdaptersAddresses` + Registro).
//!
//! 100 % offline, sin subprocesos y con cierre determinista de handles.

/// Fila normalizada de conexión TCP (IPv4 o IPv6) con proceso propietario.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConexionTcp {
    pub estado: &'static str,
    pub direccion_local: String,
    pub puerto_local: u16,
    pub direccion_remota: String,
    pub puerto_remoto: u16,
    pub pid: u32,
    pub proceso: String,
}

/// Información del adaptador de red principal activo con IPv4.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfoAdaptador {
    pub nombre: String,
    pub descripcion: String,
    pub indice: u32,
    pub velocidad: String,
    pub ip: String,
    pub mascara: String,
    pub gateway: String,
    pub dns: Vec<String>,
    pub dns_dhcp: bool,
    pub dns_origen: String,
}

// ---------------------------------------------------------------------------
// Helpers puros (compilan en todas las plataformas y son testeables)
// ---------------------------------------------------------------------------

/// Convierte un puerto en orden de red (alojado en los 16 bits bajos de un
/// `DWORD` de IP Helper) a entero de host `u16`.
pub(crate) fn puerto_red_a_host(raw: u32) -> u16 {
    u16::from_be((raw & 0xFFFF) as u16)
}

/// Mapea el código numérico `MIB_TCP_STATE` a la etiqueta usada por el contrato
/// JSON (`Get-NetTCPConnection.State`). Devuelve `None` para valores desconocidos
/// o fuera de rango (p. ej. `Bound`).
pub(crate) fn estado_tcp_a_str(codigo: u32) -> Option<&'static str> {
    match codigo {
        1 => Some("Closed"),
        2 => Some("Listen"),
        3 => Some("SynSent"),
        4 => Some("SynReceived"),
        5 => Some("Established"),
        6 => Some("FinWait1"),
        7 => Some("FinWait2"),
        8 => Some("CloseWait"),
        9 => Some("Closing"),
        10 => Some("LastAck"),
        11 => Some("TimeWait"),
        12 => Some("DeleteTcb"),
        _ => None,
    }
}

/// Convierte una longitud de prefijo IPv4 (`1..=32`) a máscara decimal con
/// puntos (`"255.255.255.0"`). Devuelve `""` para `0` o `> 32`.
pub(crate) fn prefijo_a_mascara(bits: u8) -> String {
    if bits == 0 || bits > 32 {
        return String::new();
    }
    let mascara = u32::MAX.checked_shl(32 - u32::from(bits)).unwrap_or(0);
    let b = mascara.to_be_bytes();
    format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3])
}

/// Formatea un valor con hasta 1 decimal, omitiendo `.0` cuando es exacto.
fn formatear_unidad(valor: f64, unidad: &str) -> String {
    let decimas = (valor * 10.0).round() as u64;
    if decimas.is_multiple_of(10) {
        format!("{} {unidad}", decimas / 10)
    } else {
        format!("{}.{} {unidad}", decimas / 10, decimas % 10)
    }
}

/// Formatea la velocidad de enlace en bits/s a una cadena legible
/// (`"1 Gbps"`, `"2.5 Gbps"`, `"100 Mbps"`, `"512 Kbps"`, `"500 bps"`).
/// Devuelve `""` si es `0` o `u64::MAX` (centinela de velocidad desconocida).
pub(crate) fn formatear_velocidad(bps: u64) -> String {
    if bps == 0 || bps == u64::MAX {
        return String::new();
    }
    if bps >= 1_000_000_000 {
        formatear_unidad(bps as f64 / 1_000_000_000.0, "Gbps")
    } else if bps >= 1_000_000 {
        formatear_unidad(bps as f64 / 1_000_000.0, "Mbps")
    } else if bps >= 1_000 {
        formatear_unidad(bps as f64 / 1_000.0, "Kbps")
    } else {
        format!("{bps} bps")
    }
}

/// Extrae el nombre base del ejecutable desde una ruta completa y elimina el
/// sufijo `.exe` (sin distinguir mayúsculas/minúsculas) para igualar el formato
/// de `Get-Process.ProcessName`.
pub(crate) fn extraer_nombre_proceso(ruta: &str) -> String {
    let base = ruta.rsplit(['\\', '/']).next().unwrap_or("").trim();
    if base.is_empty() {
        return String::new();
    }
    if base.len() >= 4
        && base.is_char_boundary(base.len() - 4)
        && base[base.len() - 4..].eq_ignore_ascii_case(".exe")
    {
        base[..base.len() - 4].to_string()
    } else {
        base.to_string()
    }
}

/// Comprueba si una cadena de servidores DNS (separada por comas, espacios o
/// punto y coma) contiene al menos una dirección IPv4 válida.
#[cfg_attr(not(windows), allow(dead_code))]
fn contiene_ipv4_valida(texto: &str) -> bool {
    texto
        .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .map(str::trim)
        .any(|p| !p.is_empty() && crate::api_common::es_ipv4(p))
}

/// Determina `(dns_dhcp, dns_origen)` a partir de los valores del Registro de
/// la interfaz y el flag `IP_ADAPTER_DHCP_ENABLED` del adaptador.
#[cfg_attr(not(windows), allow(dead_code))]
fn resolver_origen_dns(
    name_server: Option<&str>,
    dhcp_name_server: Option<&str>,
    enable_dhcp: Option<u32>,
    flag_dhcp: bool,
    hay_dns: bool,
) -> (bool, String) {
    if name_server.map(contiene_ipv4_valida).unwrap_or(false) {
        return (false, "Estático (manual)".to_string());
    }
    let dhcp_activo = enable_dhcp.map(|v| v != 0).unwrap_or(flag_dhcp)
        || dhcp_name_server.map(contiene_ipv4_valida).unwrap_or(false);
    if dhcp_activo {
        (true, "DHCP".to_string())
    } else if hay_dns {
        (false, "Estático (manual)".to_string())
    } else {
        (false, String::new())
    }
}

// ---------------------------------------------------------------------------
// Implementación Windows (IP Helper API + WinSock + Threading + Registro)
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod imp {
    use super::{
        estado_tcp_a_str, extraer_nombre_proceso, formatear_velocidad, prefijo_a_mascara,
        puerto_red_a_host, resolver_origen_dns, ConexionTcp, InfoAdaptador,
    };
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::mem::{offset_of, size_of};
    use std::net::{Ipv4Addr, Ipv6Addr};
    use std::ptr::addr_of;

    use windows::core::PWSTR;
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_BUFFER_OVERFLOW, ERROR_INSUFFICIENT_BUFFER, HANDLE, NO_ERROR,
    };
    use windows::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GetExtendedTcpTable, GAA_FLAG_INCLUDE_GATEWAYS,
        GAA_FLAG_INCLUDE_PREFIX, IP_ADAPTER_ADDRESSES_LH, MIB_TCP6ROW_OWNER_PID,
        MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
        TCP_TABLE_OWNER_PID_ALL,
    };
    use windows::Win32::Networking::WinSock::{
        AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR, SOCKADDR_IN, SOCKET_ADDRESS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    /// `IfOperStatusUp` en `IF_OPER_STATUS` (evita importar `Ndis`).
    const IF_OPER_STATUS_UP: i32 = 1;
    /// `IF_TYPE_SOFTWARE_LOOPBACK`.
    const IF_TYPE_LOOPBACK: u32 = 24;
    /// `IF_TYPE_TUNNEL`.
    const IF_TYPE_TUNNEL_VAL: u32 = 131;
    /// Bit `IP_ADAPTER_DHCP_ENABLED` en `IP_ADAPTER_ADDRESSES_LH.Flags`.
    const IP_ADAPTER_DHCP_ENABLED: u32 = 0x0000_0004;

    /// Guard RAII para `HANDLE` de proceso: asegura `CloseHandle` al salir de ámbito.
    struct ProcessHandle(HANDLE);

    impl Drop for ProcessHandle {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    /// Resuelve el nombre del proceso para un PID usando caché por llamada.
    fn nombre_proceso_por_pid(pid: u32, cache: &mut HashMap<u32, String>) -> String {
        if let Some(nombre) = cache.get(&pid) {
            return nombre.clone();
        }
        let nombre = if pid == 0 || pid == 4 {
            "Sistema".to_string()
        } else {
            consultar_nombre_proceso(pid).unwrap_or_else(|| "Desconocido".to_string())
        };
        cache.insert(pid, nombre.clone());
        nombre
    }

    /// Consulta el nombre del ejecutable vía `OpenProcess` + `QueryFullProcessImageNameW`.
    fn consultar_nombre_proceso(pid: u32) -> Option<String> {
        let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
        let handle = ProcessHandle(raw);

        let mut buf = vec![0u16; 512];
        let mut len = buf.len() as u32;
        let ok = unsafe {
            QueryFullProcessImageNameW(
                handle.0,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
        };
        if ok.is_err() || len == 0 {
            return None;
        }
        let ruta = String::from_utf16_lossy(&buf[..len as usize]);
        let nombre = extraer_nombre_proceso(&ruta);
        if nombre.is_empty() {
            None
        } else {
            Some(nombre)
        }
    }

    /// Obtiene el buffer crudo (alineado a `u64`) de `GetExtendedTcpTable` para
    /// una familia de direcciones (`AF_INET` o `AF_INET6`), reintentando hasta
    /// 3 veces si el tamaño crece entre llamadas.
    fn obtener_tabla_tcp(familia: u32) -> Result<Vec<u64>, String> {
        let mut tam: u32 = 0;
        let rc_inicial = unsafe {
            GetExtendedTcpTable(None, &mut tam, false, familia, TCP_TABLE_OWNER_PID_ALL, 0)
        };
        if rc_inicial == NO_ERROR.0 || tam == 0 {
            return Ok(Vec::new());
        }
        if rc_inicial != ERROR_INSUFFICIENT_BUFFER.0 {
            return Err(format!(
                "GetExtendedTcpTable (consulta tamaño, familia {familia}) falló con código {rc_inicial}"
            ));
        }

        for _ in 0..3 {
            let palabras = (tam as usize).div_ceil(size_of::<u64>());
            let mut buf = vec![0u64; palabras];
            let mut tam_actual = (buf.len() * size_of::<u64>()) as u32;
            let rc = unsafe {
                GetExtendedTcpTable(
                    Some(buf.as_mut_ptr() as *mut c_void),
                    &mut tam_actual,
                    false,
                    familia,
                    TCP_TABLE_OWNER_PID_ALL,
                    0,
                )
            };
            if rc == NO_ERROR.0 {
                return Ok(buf);
            }
            if rc == ERROR_INSUFFICIENT_BUFFER.0 {
                tam = tam_actual.max(tam.saturating_add(4096));
                continue;
            }
            return Err(format!(
                "GetExtendedTcpTable (lectura, familia {familia}) falló con código {rc}"
            ));
        }

        Err(format!(
            "GetExtendedTcpTable (familia {familia}) agotó los reintentos por crecimiento del buffer"
        ))
    }

    /// Lee y añade las conexiones TCP IPv4 a `salida`.
    fn leer_tcp_v4(
        salida: &mut Vec<ConexionTcp>,
        cache: &mut HashMap<u32, String>,
    ) -> Result<(), String> {
        let buf = obtener_tabla_tcp(u32::from(AF_INET.0))?;
        let bytes_totales = buf.len() * size_of::<u64>();
        let cabecera = offset_of!(MIB_TCPTABLE_OWNER_PID, table);
        if bytes_totales < cabecera {
            return Ok(());
        }
        let tabla = buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID;
        let num = unsafe { (*tabla).dwNumEntries as usize };
        let max_filas = (bytes_totales - cabecera) / size_of::<MIB_TCPROW_OWNER_PID>();
        let filas_seguras = num.min(max_filas);
        if filas_seguras == 0 {
            return Ok(());
        }
        let ptr_filas = unsafe { addr_of!((*tabla).table) as *const MIB_TCPROW_OWNER_PID };
        let filas = unsafe { std::slice::from_raw_parts(ptr_filas, filas_seguras) };

        for fila in filas {
            let Some(estado) = estado_tcp_a_str(fila.dwState) else {
                continue;
            };
            let direccion_local = Ipv4Addr::from(fila.dwLocalAddr.to_ne_bytes()).to_string();
            let direccion_remota = Ipv4Addr::from(fila.dwRemoteAddr.to_ne_bytes()).to_string();
            let puerto_local = puerto_red_a_host(fila.dwLocalPort);
            let puerto_remoto = puerto_red_a_host(fila.dwRemotePort);
            let pid = fila.dwOwningPid;
            let proceso = nombre_proceso_por_pid(pid, cache);
            salida.push(ConexionTcp {
                estado,
                direccion_local,
                puerto_local,
                direccion_remota,
                puerto_remoto,
                pid,
                proceso,
            });
        }
        Ok(())
    }

    /// Lee y añade las conexiones TCP IPv6 a `salida`.
    fn leer_tcp_v6(
        salida: &mut Vec<ConexionTcp>,
        cache: &mut HashMap<u32, String>,
    ) -> Result<(), String> {
        let buf = obtener_tabla_tcp(u32::from(AF_INET6.0))?;
        let bytes_totales = buf.len() * size_of::<u64>();
        let cabecera = offset_of!(MIB_TCP6TABLE_OWNER_PID, table);
        if bytes_totales < cabecera {
            return Ok(());
        }
        let tabla = buf.as_ptr() as *const MIB_TCP6TABLE_OWNER_PID;
        let num = unsafe { (*tabla).dwNumEntries as usize };
        let max_filas = (bytes_totales - cabecera) / size_of::<MIB_TCP6ROW_OWNER_PID>();
        let filas_seguras = num.min(max_filas);
        if filas_seguras == 0 {
            return Ok(());
        }
        let ptr_filas = unsafe { addr_of!((*tabla).table) as *const MIB_TCP6ROW_OWNER_PID };
        let filas = unsafe { std::slice::from_raw_parts(ptr_filas, filas_seguras) };

        for fila in filas {
            let Some(estado) = estado_tcp_a_str(fila.dwState) else {
                continue;
            };
            let direccion_local = Ipv6Addr::from(fila.ucLocalAddr).to_string();
            let direccion_remota = Ipv6Addr::from(fila.ucRemoteAddr).to_string();
            let puerto_local = puerto_red_a_host(fila.dwLocalPort);
            let puerto_remoto = puerto_red_a_host(fila.dwRemotePort);
            let pid = fila.dwOwningPid;
            let proceso = nombre_proceso_por_pid(pid, cache);
            salida.push(ConexionTcp {
                estado,
                direccion_local,
                puerto_local,
                direccion_remota,
                puerto_remoto,
                pid,
                proceso,
            });
        }
        Ok(())
    }

    /// Lista todas las conexiones TCP IPv4 e IPv6 con resolución de proceso.
    pub fn listar_conexiones_tcp() -> Result<Vec<ConexionTcp>, String> {
        let mut conexiones = Vec::new();
        let mut cache_procesos: HashMap<u32, String> = HashMap::new();

        let err_v4 = leer_tcp_v4(&mut conexiones, &mut cache_procesos).err();
        let err_v6 = leer_tcp_v6(&mut conexiones, &mut cache_procesos).err();

        // Si ambas fallan, propaga el error; si solo una falla (p. ej. IPv6
        // deshabilitado en el equipo), devolvemos lo obtenido por la otra.
        if let (Some(e4), Some(e6)) = (err_v4, err_v6) {
            return Err(format!("{e4}; {e6}"));
        }

        // Orden final: "Listen" primero, luego por puerto_local ascendente y
        // desempate determinista por direccion_local y pid.
        conexiones.sort_by(|a, b| {
            let listen_a = a.estado == "Listen";
            let listen_b = b.estado == "Listen";
            listen_b
                .cmp(&listen_a)
                .then_with(|| a.puerto_local.cmp(&b.puerto_local))
                .then_with(|| a.direccion_local.cmp(&b.direccion_local))
                .then_with(|| a.pid.cmp(&b.pid))
        });

        Ok(conexiones)
    }

    /// Extrae una dirección IPv4 desde un `SOCKET_ADDRESS` si su familia es `AF_INET`.
    fn sockaddr_a_ipv4(sa: &SOCKET_ADDRESS) -> Option<String> {
        if sa.lpSockaddr.is_null() || (sa.iSockaddrLength as usize) < size_of::<SOCKADDR_IN>() {
            return None;
        }
        let base: &SOCKADDR = unsafe { &*sa.lpSockaddr };
        if base.sa_family != AF_INET {
            return None;
        }
        let sin = sa.lpSockaddr as *const SOCKADDR_IN;
        let addr_raw = unsafe { (*sin).sin_addr.S_un.S_addr };
        Some(Ipv4Addr::from(addr_raw.to_ne_bytes()).to_string())
    }

    /// Consulta el Registro para determinar el origen real del DNS de la interfaz
    /// identificada por `adapter_guid` (`AdapterName`, p. ej. `"{...}"`).
    fn origen_dns_interfaz(adapter_guid: &str, flag_dhcp: bool, hay_dns: bool) -> (bool, String) {
        if adapter_guid.is_empty() {
            return resolver_origen_dns(None, None, None, flag_dhcp, hay_dns);
        }
        let subclave = format!(
            r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\{adapter_guid}"
        );
        let (_, _, val_ns) = crate::win_reg::leer_valor("HKLM", &subclave, "NameServer");
        let (_, _, val_dhcp_ns) = crate::win_reg::leer_valor("HKLM", &subclave, "DhcpNameServer");
        let (_, _, val_enable_dhcp) = crate::win_reg::leer_valor("HKLM", &subclave, "EnableDHCP");

        let ns = val_ns.as_ref().and_then(|v| v.as_str());
        let dhcp_ns = val_dhcp_ns.as_ref().and_then(|v| v.as_str());
        let enable_dhcp = val_enable_dhcp
            .as_ref()
            .and_then(|v| v.as_u64())
            .map(|n| n as u32);

        resolver_origen_dns(ns, dhcp_ns, enable_dhcp, flag_dhcp, hay_dns)
    }

    /// Candidato interno para elegir el adaptador principal.
    struct CandidatoAdaptador {
        tiene_gateway: bool,
        velocidad_bps: u64,
        indice: u32,
        info: InfoAdaptador,
    }

    /// Obtiene información del adaptador de red principal activo con IPv4.
    pub fn info_adaptador_principal() -> Option<InfoAdaptador> {
        let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_INCLUDE_PREFIX;
        let mut tam: u32 = 16 * 1024;
        let mut buf: Vec<u64> = Vec::new();

        let mut exito = false;
        for _ in 0..4 {
            let palabras = (tam as usize).div_ceil(size_of::<u64>());
            buf.resize(palabras, 0);
            let mut tam_actual = (buf.len() * size_of::<u64>()) as u32;
            let rc = unsafe {
                GetAdaptersAddresses(
                    u32::from(AF_UNSPEC.0),
                    flags,
                    None,
                    Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH),
                    &mut tam_actual,
                )
            };
            if rc == NO_ERROR.0 {
                exito = true;
                break;
            }
            if rc == ERROR_BUFFER_OVERFLOW.0 {
                tam = tam_actual.max(tam.saturating_mul(2));
                continue;
            }
            return None;
        }
        if !exito || buf.is_empty() {
            return None;
        }

        let mut candidatos: Vec<CandidatoAdaptador> = Vec::new();
        let mut ptr = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;

        while !ptr.is_null() {
            let ad = unsafe { &*ptr };
            ptr = ad.Next;

            if ad.OperStatus.0 != IF_OPER_STATUS_UP {
                continue;
            }
            if ad.IfType == IF_TYPE_LOOPBACK || ad.IfType == IF_TYPE_TUNNEL_VAL {
                continue;
            }

            // Primera dirección unicast IPv4 válida (no APIPA, no loopback).
            let mut ip_valida: Option<(String, u8)> = None;
            let mut u_ptr = ad.FirstUnicastAddress;
            while !u_ptr.is_null() {
                let u = unsafe { &*u_ptr };
                u_ptr = u.Next;
                if let Some(ip) = sockaddr_a_ipv4(&u.Address) {
                    if !ip.starts_with("169.254.") && !ip.starts_with("127.") && ip != "0.0.0.0" {
                        ip_valida = Some((ip, u.OnLinkPrefixLength));
                        break;
                    }
                }
            }
            let Some((ip, prefijo)) = ip_valida else {
                continue;
            };

            // Primera puerta de enlace IPv4 válida.
            let mut gateway = String::new();
            let mut g_ptr = ad.FirstGatewayAddress;
            while !g_ptr.is_null() {
                let g = unsafe { &*g_ptr };
                g_ptr = g.Next;
                if let Some(gw) = sockaddr_a_ipv4(&g.Address) {
                    if gw != "0.0.0.0" {
                        gateway = gw;
                        break;
                    }
                }
            }

            // Servidores DNS IPv4 válidos sin duplicados.
            let mut dns: Vec<String> = Vec::new();
            let mut d_ptr = ad.FirstDnsServerAddress;
            while !d_ptr.is_null() {
                let d = unsafe { &*d_ptr };
                d_ptr = d.Next;
                if let Some(srv) = sockaddr_a_ipv4(&d.Address) {
                    if srv != "0.0.0.0" && !dns.iter().any(|x| x == &srv) {
                        dns.push(srv);
                    }
                }
            }

            let nombre = if ad.FriendlyName.is_null() {
                String::new()
            } else {
                unsafe { ad.FriendlyName.to_string().unwrap_or_default() }
                    .trim()
                    .to_string()
            };
            let descripcion = if ad.Description.is_null() {
                String::new()
            } else {
                unsafe { ad.Description.to_string().unwrap_or_default() }
                    .trim()
                    .to_string()
            };
            let adapter_guid = if ad.AdapterName.is_null() {
                String::new()
            } else {
                unsafe { ad.AdapterName.to_string().unwrap_or_default() }
                    .trim()
                    .to_string()
            };

            let indice = unsafe { ad.Anonymous1.Anonymous.IfIndex };
            let flag_dhcp = (unsafe { ad.Anonymous2.Flags } & IP_ADAPTER_DHCP_ENABLED) != 0;
            let velocidad_bps = if ad.TransmitLinkSpeed == u64::MAX {
                0
            } else {
                ad.TransmitLinkSpeed
            };

            let (dns_dhcp, dns_origen) =
                origen_dns_interfaz(&adapter_guid, flag_dhcp, !dns.is_empty());

            candidatos.push(CandidatoAdaptador {
                tiene_gateway: !gateway.is_empty(),
                velocidad_bps,
                indice,
                info: InfoAdaptador {
                    nombre,
                    descripcion,
                    indice,
                    velocidad: formatear_velocidad(ad.TransmitLinkSpeed),
                    ip,
                    mascara: prefijo_a_mascara(prefijo),
                    gateway,
                    dns,
                    dns_dhcp,
                    dns_origen,
                },
            });
        }

        // Prioridad: 1) tiene gateway IPv4, 2) mayor TransmitLinkSpeed, 3) menor IfIndex.
        candidatos.sort_by(|a, b| {
            b.tiene_gateway
                .cmp(&a.tiene_gateway)
                .then_with(|| b.velocidad_bps.cmp(&a.velocidad_bps))
                .then_with(|| a.indice.cmp(&b.indice))
        });

        candidatos.into_iter().next().map(|c| c.info)
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{ConexionTcp, InfoAdaptador};

    pub fn listar_conexiones_tcp() -> Result<Vec<ConexionTcp>, String> {
        Err("Consulta nativa de conexiones TCP solo disponible en Windows".to_string())
    }

    pub fn info_adaptador_principal() -> Option<InfoAdaptador> {
        None
    }
}

/// Lista las conexiones TCP activas (IPv4 e IPv6) con nombre de proceso propietario.
pub fn listar_conexiones_tcp() -> Result<Vec<ConexionTcp>, String> {
    imp::listar_conexiones_tcp()
}

/// Devuelve la información del adaptador de red principal activo con IPv4.
pub fn info_adaptador_principal() -> Option<InfoAdaptador> {
    imp::info_adaptador_principal()
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puerto_red_a_host_convierte_big_endian() {
        assert_eq!(puerto_red_a_host(0x5000), 80);
        assert_eq!(puerto_red_a_host(0xBB01), 443);
        assert_eq!(puerto_red_a_host(0), 0);
        // Los 16 bits altos deben ignorarse.
        assert_eq!(puerto_red_a_host(0xFFFF_5000), 80);
    }

    #[test]
    fn estado_tcp_mapea_codigos_conocidos() {
        assert_eq!(estado_tcp_a_str(1), Some("Closed"));
        assert_eq!(estado_tcp_a_str(2), Some("Listen"));
        assert_eq!(estado_tcp_a_str(5), Some("Established"));
        assert_eq!(estado_tcp_a_str(11), Some("TimeWait"));
        assert_eq!(estado_tcp_a_str(12), Some("DeleteTcb"));
        assert_eq!(estado_tcp_a_str(0), None);
        assert_eq!(estado_tcp_a_str(100), None);
    }

    #[test]
    fn prefijo_a_mascara_ipv4() {
        assert_eq!(prefijo_a_mascara(24), "255.255.255.0");
        assert_eq!(prefijo_a_mascara(16), "255.255.0.0");
        assert_eq!(prefijo_a_mascara(32), "255.255.255.255");
        assert_eq!(prefijo_a_mascara(0), "");
        assert_eq!(prefijo_a_mascara(33), "");
    }

    #[test]
    fn formatear_velocidad_legible() {
        assert_eq!(formatear_velocidad(1_000_000_000), "1 Gbps");
        assert_eq!(formatear_velocidad(2_500_000_000), "2.5 Gbps");
        assert_eq!(formatear_velocidad(100_000_000), "100 Mbps");
        assert_eq!(formatear_velocidad(10_000_000), "10 Mbps");
        assert_eq!(formatear_velocidad(512_000), "512 Kbps");
        assert_eq!(formatear_velocidad(500), "500 bps");
        assert_eq!(formatear_velocidad(0), "");
        assert_eq!(formatear_velocidad(u64::MAX), "");
    }

    #[test]
    fn extraer_nombre_proceso_quita_ruta_y_exe() {
        assert_eq!(
            extraer_nombre_proceso(r"C:\Windows\System32\svchost.exe"),
            "svchost"
        );
        assert_eq!(
            extraer_nombre_proceso(r"\Device\HarddiskVolume3\Program Files\App\CHROME.EXE"),
            "CHROME"
        );
        assert_eq!(extraer_nombre_proceso("System"), "System");
        assert_eq!(extraer_nombre_proceso(""), "");
    }

    #[test]
    fn resolver_origen_dns_prioriza_nameserver_estatico() {
        assert_eq!(
            resolver_origen_dns(
                Some("1.1.1.1,8.8.8.8"),
                Some("192.168.1.1"),
                Some(1),
                true,
                true
            ),
            (false, "Estático (manual)".to_string())
        );
        assert_eq!(
            resolver_origen_dns(Some(""), Some("192.168.1.1"), Some(1), true, true),
            (true, "DHCP".to_string())
        );
        assert_eq!(
            resolver_origen_dns(None, None, Some(0), false, true),
            (false, "Estático (manual)".to_string())
        );
        assert_eq!(
            resolver_origen_dns(None, None, Some(0), false, false),
            (false, String::new())
        );
    }

    #[cfg(windows)]
    #[test]
    fn smoke_listar_conexiones_tcp_windows() {
        let conexiones = listar_conexiones_tcp().expect("listar_conexiones_tcp debe devolver Ok");
        for c in &conexiones {
            assert!(!c.estado.is_empty(), "estado no debe estar vacío");
            assert!(!c.proceso.is_empty(), "proceso no debe estar vacío");
        }
    }

    #[cfg(windows)]
    #[test]
    fn smoke_info_adaptador_principal_windows() {
        if let Some(a) = info_adaptador_principal() {
            assert!(
                !a.nombre.is_empty(),
                "nombre de adaptador no debe estar vacío"
            );
            assert!(!a.ip.is_empty(), "ip no debe estar vacía");
            if !a.mascara.is_empty() {
                assert!(
                    crate::api_common::es_ipv4(&a.mascara),
                    "mascara debe ser IPv4 válida: {}",
                    a.mascara
                );
            }
        }
    }
}
