//! Gestión nativa de servicios de Windows vía Win32 SCM
//! (`windows::Win32::System::Services`).
//!
//! Sustituye las invocaciones a PowerShell (`Get-Service`, `Restart-Service`) y
//! `net.exe` (`net stop` / `net start`) en `procesos.rs` y `sistema.rs`.
//! 100 % offline, sin subprocesos y con cierre determinista de handles
//! mediante el guard RAII [`ScHandle`].

use std::time::Duration;

/// Información básica de un servicio de Windows obtenida del SCM.
#[derive(Debug, Clone)]
pub struct InfoServicio {
    pub nombre: String,
    pub display_name: String,
    pub estado_num: u32,
    pub tipo_inicio_num: u32,
}

#[cfg(windows)]
mod imp {
    use super::InfoServicio;
    use std::time::{Duration, Instant};

    use windows::core::{Error as WinError, PCWSTR};
    use windows::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_INSUFFICIENT_BUFFER, ERROR_MORE_DATA,
        ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_CANNOT_ACCEPT_CTRL,
        ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_NOT_ACTIVE, WIN32_ERROR,
    };
    use windows::Win32::System::Services::{
        CloseServiceHandle, ControlService, EnumDependentServicesW, OpenSCManagerW, OpenServiceW,
        QueryServiceConfigW, QueryServiceStatusEx, StartServiceW, ENUM_SERVICE_STATUSW,
        QUERY_SERVICE_CONFIGW, SC_HANDLE, SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO,
        SERVICE_ACTIVE, SERVICE_CONTROL_STOP, SERVICE_ENUMERATE_DEPENDENTS, SERVICE_QUERY_CONFIG,
        SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START, SERVICE_STATUS,
        SERVICE_STATUS_PROCESS, SERVICE_STOP, SERVICE_STOPPED, SERVICE_STOP_PENDING,
    };

    /// Intervalo entre sondeos de estado al esperar arranque o parada.
    const INTERVALO_SONDEO: Duration = Duration::from_millis(150);

    /// Guard RAII para `SC_HANDLE`: cierra el handle automáticamente al salir
    /// de ámbito evitando fugas incluso en retornos tempranos.
    struct ScHandle(SC_HANDLE);

    impl Drop for ScHandle {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = CloseServiceHandle(self.0);
                }
            }
        }
    }

    /// Codifica una cadena Rust a UTF-16 terminado en `\0`.
    fn a_utf16_nulo(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Extrae el código `WIN32_ERROR` desde un `windows::core::Error`, si aplica.
    fn codigo_win32(err: &WinError) -> Option<WIN32_ERROR> {
        WIN32_ERROR::from_error(err)
    }

    /// Formatea un error Win32 a un mensaje legible, mapeando
    /// `ERROR_ACCESS_DENIED` a aviso de privilegios de administrador.
    fn formatear_error(operacion: &str, err: &WinError) -> String {
        if codigo_win32(err) == Some(ERROR_ACCESS_DENIED) {
            return format!(
                "Permiso denegado: se requieren privilegios de administrador ({operacion})"
            );
        }
        format!("{operacion}: {err}")
    }

    /// Abre el SCM local con `SC_MANAGER_CONNECT` (no requiere administrador).
    fn abrir_scm() -> Result<ScHandle, String> {
        let h = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) }
            .map_err(|e| formatear_error("No se pudo abrir el Administrador de servicios", &e))?;
        Ok(ScHandle(h))
    }

    /// Abre un servicio concreto con los derechos pedidos.
    fn abrir_servicio(scm: &ScHandle, nombre: &str, acceso: u32) -> Result<ScHandle, WinError> {
        let nombre_w = a_utf16_nulo(nombre);
        let h = unsafe { OpenServiceW(scm.0, PCWSTR::from_raw(nombre_w.as_ptr()), acceso) }?;
        Ok(ScHandle(h))
    }

    /// Consulta el estado actual (`dwCurrentState`) mediante `QueryServiceStatusEx`.
    fn consultar_estado_num(svc: &ScHandle, nombre: &str) -> Result<u32, String> {
        let mut buf = [0u8; std::mem::size_of::<SERVICE_STATUS_PROCESS>()];
        let mut needed = 0u32;
        unsafe {
            QueryServiceStatusEx(
                svc.0,
                SC_STATUS_PROCESS_INFO,
                Some(&mut buf),
                &mut needed,
            )
        }
        .map_err(|e| formatear_error(&format!("Error al consultar estado de '{nombre}'"), &e))?;

        let status = unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const SERVICE_STATUS_PROCESS) };
        Ok(status.dwCurrentState.0)
    }

    /// Consulta `lpDisplayName` y `dwStartType` mediante `QueryServiceConfigW`
    /// (doble llamada: primero tamaño, luego buffer alineado).
    fn consultar_config(svc: &ScHandle, nombre: &str) -> Result<(String, u32), String> {
        let mut needed = 0u32;
        let primera = unsafe { QueryServiceConfigW(svc.0, None, 0, &mut needed) };
        if let Err(ref e) = primera {
            if codigo_win32(e) != Some(ERROR_INSUFFICIENT_BUFFER) || needed == 0 {
                return Err(formatear_error(
                    &format!("Error al consultar configuración de '{nombre}'"),
                    e,
                ));
            }
        }
        if needed == 0 {
            return Ok((String::new(), 0));
        }

        // Buffer alineado a 8 bytes para los punteros de QUERY_SERVICE_CONFIGW.
        let palabras = (needed as usize).div_ceil(std::mem::size_of::<u64>());
        let mut buf = vec![0u64; palabras];
        let mut needed2 = 0u32;
        unsafe {
            QueryServiceConfigW(
                svc.0,
                Some(buf.as_mut_ptr() as *mut QUERY_SERVICE_CONFIGW),
                needed,
                &mut needed2,
            )
        }
        .map_err(|e| {
            formatear_error(
                &format!("Error al leer configuración de '{nombre}'"),
                &e,
            )
        })?;

        let cfg = unsafe { &*(buf.as_ptr() as *const QUERY_SERVICE_CONFIGW) };
        let display_name = if cfg.lpDisplayName.is_null() {
            String::new()
        } else {
            unsafe { cfg.lpDisplayName.to_string() }.unwrap_or_default()
        };
        Ok((display_name, cfg.dwStartType.0))
    }

    /// Enumera los nombres de servicios dependientes actualmente activos
    /// (`SERVICE_ACTIVE`). Windows los devuelve en el orden en que deben
    /// detenerse (dependientes más profundos primero).
    fn enumerar_dependientes_activos(svc: &ScHandle) -> Vec<String> {
        let mut bytes_needed = 0u32;
        let mut services_returned = 0u32;
        let primera = unsafe {
            EnumDependentServicesW(
                svc.0,
                SERVICE_ACTIVE,
                None,
                0,
                &mut bytes_needed,
                &mut services_returned,
            )
        };
        match primera {
            Ok(()) => return Vec::new(),
            Err(ref e) if codigo_win32(e) == Some(ERROR_MORE_DATA) && bytes_needed > 0 => {}
            Err(_) => return Vec::new(),
        }

        let palabras = (bytes_needed as usize).div_ceil(std::mem::size_of::<u64>());
        let mut buf = vec![0u64; palabras];
        let mut bytes_needed2 = 0u32;
        let mut count = 0u32;
        let res = unsafe {
            EnumDependentServicesW(
                svc.0,
                SERVICE_ACTIVE,
                Some(buf.as_mut_ptr() as *mut ENUM_SERVICE_STATUSW),
                bytes_needed,
                &mut bytes_needed2,
                &mut count,
            )
        };
        if res.is_err() || count == 0 {
            return Vec::new();
        }

        let slice = unsafe {
            std::slice::from_raw_parts(buf.as_ptr() as *const ENUM_SERVICE_STATUSW, count as usize)
        };
        let mut nombres = Vec::with_capacity(count as usize);
        for item in slice {
            if !item.lpServiceName.is_null() {
                if let Ok(s) = unsafe { item.lpServiceName.to_string() } {
                    if !s.is_empty() {
                        nombres.push(s);
                    }
                }
            }
        }
        nombres
    }

    pub fn consultar_servicios(nombres: &[&str]) -> Result<Vec<InfoServicio>, String> {
        if nombres.is_empty() {
            return Ok(Vec::new());
        }
        let scm = abrir_scm()?;
        let mut salida = Vec::with_capacity(nombres.len());
        for &nombre in nombres {
            let svc = match abrir_servicio(
                &scm,
                nombre,
                SERVICE_QUERY_STATUS | SERVICE_QUERY_CONFIG,
            ) {
                Ok(s) => s,
                Err(e) if codigo_win32(&e) == Some(ERROR_SERVICE_DOES_NOT_EXIST) => continue,
                Err(e) => {
                    return Err(formatear_error(
                        &format!("No se pudo abrir el servicio '{nombre}'"),
                        &e,
                    ));
                }
            };
            let estado_num = consultar_estado_num(&svc, nombre)?;
            let (display_name, tipo_inicio_num) = consultar_config(&svc, nombre)?;
            salida.push(InfoServicio {
                nombre: nombre.to_string(),
                display_name,
                estado_num,
                tipo_inicio_num,
            });
        }
        Ok(salida)
    }

    fn detener_servicio_con_scm(
        scm: &ScHandle,
        nombre: &str,
        deadline: Instant,
        profundidad: u8,
    ) -> Result<bool, String> {
        if profundidad > 8 {
            return Err(format!(
                "Cadena de dependencias demasiado profunda al detener '{nombre}'"
            ));
        }

        let svc = abrir_servicio(
            scm,
            nombre,
            SERVICE_STOP | SERVICE_QUERY_STATUS | SERVICE_ENUMERATE_DEPENDENTS,
        )
        .map_err(|e| formatear_error(&format!("No se pudo abrir el servicio '{nombre}'"), &e))?;

        let estado_inicial = consultar_estado_num(&svc, nombre)?;
        if estado_inicial == SERVICE_STOPPED.0 {
            return Ok(false);
        }

        // Detener primero los servicios dependientes activos en orden.
        let dependientes = enumerar_dependientes_activos(&svc);
        for dep in dependientes {
            detener_servicio_con_scm(scm, &dep, deadline, profundidad + 1)?;
        }

        // Enviar orden de parada (si no está ya en parada pendiente).
        let mut status = SERVICE_STATUS::default();
        if estado_inicial != SERVICE_STOP_PENDING.0 {
            if let Err(e) = unsafe { ControlService(svc.0, SERVICE_CONTROL_STOP, &mut status) } {
                let code = codigo_win32(&e);
                if code == Some(ERROR_SERVICE_NOT_ACTIVE) {
                    return Ok(false);
                }
                if code == Some(ERROR_SERVICE_CANNOT_ACCEPT_CTRL) {
                    let est = consultar_estado_num(&svc, nombre)?;
                    if est == SERVICE_STOPPED.0 {
                        return Ok(false);
                    }
                    if est != SERVICE_STOP_PENDING.0 {
                        return Err(formatear_error(
                            &format!("No se pudo detener el servicio '{nombre}'"),
                            &e,
                        ));
                    }
                } else {
                    return Err(formatear_error(
                        &format!("No se pudo detener el servicio '{nombre}'"),
                        &e,
                    ));
                }
            }
        }

        // Sondear hasta SERVICE_STOPPED o deadline.
        loop {
            let estado = consultar_estado_num(&svc, nombre)?;
            if estado == SERVICE_STOPPED.0 {
                return Ok(true);
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(format!(
                    "Tiempo de espera agotado al detener el servicio '{nombre}'"
                ));
            }
            let espera = INTERVALO_SONDEO.min(deadline.saturating_duration_since(now));
            std::thread::sleep(espera);
        }
    }

    pub fn detener_servicio(nombre: &str, timeout: Duration) -> Result<bool, String> {
        let scm = abrir_scm()?;
        let deadline = Instant::now() + timeout;
        detener_servicio_con_scm(&scm, nombre, deadline, 0)
    }

    fn iniciar_servicio_con_scm(
        scm: &ScHandle,
        nombre: &str,
        deadline: Instant,
    ) -> Result<(), String> {
        let svc = abrir_servicio(scm, nombre, SERVICE_START | SERVICE_QUERY_STATUS)
            .map_err(|e| formatear_error(&format!("No se pudo abrir el servicio '{nombre}'"), &e))?;

        if consultar_estado_num(&svc, nombre)? == SERVICE_RUNNING.0 {
            return Ok(());
        }

        if let Err(e) = unsafe { StartServiceW(svc.0, None) } {
            if codigo_win32(&e) == Some(ERROR_SERVICE_ALREADY_RUNNING) {
                return Ok(());
            }
            return Err(formatear_error(
                &format!("No se pudo iniciar el servicio '{nombre}'"),
                &e,
            ));
        }

        loop {
            let estado = consultar_estado_num(&svc, nombre)?;
            if estado == SERVICE_RUNNING.0 {
                return Ok(());
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(format!(
                    "Tiempo de espera agotado al iniciar el servicio '{nombre}'"
                ));
            }
            let espera = INTERVALO_SONDEO.min(deadline.saturating_duration_since(now));
            std::thread::sleep(espera);
        }
    }

    pub fn iniciar_servicio(nombre: &str, timeout: Duration) -> Result<(), String> {
        let scm = abrir_scm()?;
        let deadline = Instant::now() + timeout;
        iniciar_servicio_con_scm(&scm, nombre, deadline)
    }

    pub fn reiniciar_servicio(nombre: &str, timeout: Duration) -> Result<(), String> {
        let scm = abrir_scm()?;
        let deadline = Instant::now() + timeout;

        // Capturar dependientes activos antes de detener para intentar
        // levantarlos de nuevo tras reiniciar el servicio principal.
        let dependientes_previos = {
            let svc = abrir_servicio(
                &scm,
                nombre,
                SERVICE_STOP | SERVICE_QUERY_STATUS | SERVICE_ENUMERATE_DEPENDENTS,
            )
            .map_err(|e| {
                formatear_error(&format!("No se pudo abrir el servicio '{nombre}'"), &e)
            })?;
            enumerar_dependientes_activos(&svc)
        };

        let _ = detener_servicio_con_scm(&scm, nombre, deadline, 0)?;
        iniciar_servicio_con_scm(&scm, nombre, deadline)?;

        // Mejor esfuerzo: arrancar en orden inverso los dependientes que
        // estaban activos antes de la parada (dependientes directos primero).
        for dep in dependientes_previos.into_iter().rev() {
            if Instant::now() >= deadline {
                break;
            }
            let _ = iniciar_servicio_con_scm(&scm, &dep, deadline);
        }

        Ok(())
    }
}

#[cfg(not(windows))]
mod imp {
    use super::InfoServicio;
    use std::time::Duration;

    pub fn consultar_servicios(_nombres: &[&str]) -> Result<Vec<InfoServicio>, String> {
        Err("Gestión de servicios de Windows no disponible en esta plataforma".to_string())
    }

    pub fn detener_servicio(_nombre: &str, _timeout: Duration) -> Result<bool, String> {
        Err("Gestión de servicios de Windows no disponible en esta plataforma".to_string())
    }

    pub fn iniciar_servicio(_nombre: &str, _timeout: Duration) -> Result<(), String> {
        Err("Gestión de servicios de Windows no disponible en esta plataforma".to_string())
    }

    pub fn reiniciar_servicio(_nombre: &str, _timeout: Duration) -> Result<(), String> {
        Err("Gestión de servicios de Windows no disponible en esta plataforma".to_string())
    }
}

/// Consulta el estado y configuración de los servicios indicados vía SCM local
/// (solo lectura; funciona sin privilegios de administrador). Omite los que no
/// existen (`ERROR_SERVICE_DOES_NOT_EXIST`).
pub fn consultar_servicios(nombres: &[&str]) -> Result<Vec<InfoServicio>, String> {
    imp::consultar_servicios(nombres)
}

/// Detiene un servicio (y sus dependientes activos). Devuelve `Ok(true)` si se
/// detuvo ahora, `Ok(false)` si ya estaba detenido, o `Err` si falló o agotó
/// el tiempo límite.
pub fn detener_servicio(nombre: &str, timeout: Duration) -> Result<bool, String> {
    imp::detener_servicio(nombre, timeout)
}

/// Inicia un servicio si no estaba ya en ejecución y espera hasta
/// `SERVICE_RUNNING` o `timeout`.
pub fn iniciar_servicio(nombre: &str, timeout: Duration) -> Result<(), String> {
    imp::iniciar_servicio(nombre, timeout)
}

/// Reinicia un servicio deteniendo antes sus dependientes activos, arrancando
/// el servicio principal y levantando de nuevo (mejor esfuerzo) los
/// dependientes que estaban activos.
pub fn reiniciar_servicio(nombre: &str, timeout: Duration) -> Result<(), String> {
    imp::reiniciar_servicio(nombre, timeout)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn consultar_servicios_vacio_devuelve_lista_vacia() {
        let res = consultar_servicios(&[]).expect("lista vacía debe devolver Ok");
        assert!(res.is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn consultar_servicios_reales_y_omite_inexistente() {
        let res = consultar_servicios(&["EventLog", "Dnscache", "ServicioInexistente_DSTForge"])
            .expect("consulta SCM solo lectura debe funcionar sin admin");
        assert!(
            !res.is_empty(),
            "debe devolver al menos un servicio real de Windows"
        );
        assert!(
            res.iter().all(|s| s.nombre != "ServicioInexistente_DSTForge"),
            "el servicio inexistente debe omitirse"
        );
        for svc in &res {
            assert!(
                svc.estado_num > 0,
                "estado_num de {} debe ser > 0",
                svc.nombre
            );
            assert!(
                !svc.display_name.trim().is_empty(),
                "display_name de {} no debe estar vacío",
                svc.nombre
            );
        }
    }
}
