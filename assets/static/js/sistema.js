"use strict";
// DSTForge — pestaña Sistema (diagnóstico, rescate, gaming, procesos, servicios, inicio, tareas, discos, SFC/DISM, WinSAT y WinSxS).
// ---- Pestaña Sistema (Fase 3) ------------------------------------------------
// Independiente del escaneo: se puede usar sin haber escaneado discos.
// Estado persistente de la pestaña: sobrevive a los re-renderizados parciales
// (buscador, toggle de inicio, polling de mantenimiento) sin repetir peticiones.
const SISTEMA={inicio:null,discos:null,mant:null,filtro:"",filtroOrigen:"todos",cargandoInicio:false,cargandoDiscos:false,ocupadoInicioId:null,msgInicio:null,msgDiscos:null,msgMant:null,pollTimer:null,diag:null,cargandoDiag:false,msgDiag:null,msgRescate:null,ocupadoRescate:null,procesos:null,cargandoProcesos:false,agruparProcesos:true,autoProcesos:false,procTimer:null,ocupadoProceso:null,msgProcesos:null,servicios:null,cargandoServicios:false,ocupadoServicio:null,msgServicios:null,reportePrivacidad:false,reporteNota:"",modoJuego:false,ocupadoModoJuego:null,ocupadoReporte:null,msgReporte:null,info:null,cargandoInfo:false,elevando:false,msgElevar:null,winsat:null,cargandoWinsat:false,winsatTarea:null,winsatPollTimer:null,msgWinsat:null,winsatDetalles:false,gaming:null,cargandoGaming:false,msgGaming:null,tareas:null,cargandoTareas:false,filtroTareas:"",soloActivasTareas:false,mostrarWindowsTareas:false,msgTareas:null,ocupadoTareaId:null};
// Catálogo de tareas de mantenimiento — debe empatar con MANTENIMIENTO_ACCIONES
// en el backend Rust (src-tauri/src/sistema.rs).
// «lento» marca las acciones que piden confirmación (tardan varios minutos).
const MANT_TAREAS=[
  {accion:"sfc",titulo:"Comprobar integridad",cmd:"sfc /scannow",desc:"Escanea los archivos protegidos del sistema y repara los que estén dañados o corruptos.",lento:true},
  {accion:"dism_check",titulo:"Revisión rápida de imagen",cmd:"DISM /Online /Cleanup-Image /CheckHealth",desc:"Comprobación rápida del registro de la imagen: detecta daños conocidos en segundos.",lento:false},
  {accion:"dism_scan",titulo:"Escaneo profundo de imagen",cmd:"DISM /Online /Cleanup-Image /ScanHealth",desc:"Explora la imagen del sistema completa en busca de componentes dañados (más lenta).",lento:false},
  {accion:"dism_restore",titulo:"Reparar imagen del sistema",cmd:"DISM /Online /Cleanup-Image /RestoreHealth",desc:"Repara la imagen del sistema usando Windows Update. Puede tardar varios minutos.",lento:true}
];
// ---- Sección 0: Diagnóstico y Centro de Rescate (v1.3) ----------------------
// Tarjetas superiores de la pestaña «Sistema»: estado rápido del equipo,
// visor de errores críticos (BSOD/TDR/Kernel-Power) y acciones rápidas de
// rescate. GET /api/sistema/diagnostico alimenta las dos primeras;
// POST /api/sistema/rescate lanza las acciones del catálogo cerrado
// (RESCATE_ACCIONES debe empatar con acciones_rescate en el backend Rust,
// src-tauri/src/sistema.rs).
const RESCATE_ACCIONES=[
  {accion:"reiniciar_explorer",titulo:"Reiniciar Explorer",desc:"Recarga la barra de tareas, el Escritorio y el Explorador de archivos (útil si se congelan).",confirm:"Se reiniciará explorer.exe: la barra de tareas y las ventanas del Explorador se cerrarán y se volverán a abrir.\n\n¿Continuar?"},
  {accion:"reiniciar_audio",titulo:"Reiniciar audio",desc:"Reinicia el servicio «Audio de Windows» (Audiosrv). Requiere administrador.",confirm:"Se reiniciarán los servicios de audio del sistema. Requiere privilegios de administrador.\n\n¿Continuar?"},
  {accion:"limpiar_cache_iconos",titulo:"Limpiar caché de iconos",desc:"Borra la caché de iconos y miniaturas corruptas (iconcache_*.db / thumbcache_*.db).",confirm:"Se borrará la caché de iconos y miniaturas; se regenerará sola al recargar el Escritorio.\n\n¿Continuar?"},
  {accion:"purgar_windows_update",titulo:"Purgar caché de Windows Update",desc:"Vacía SoftwareDistribution\\Download parando wuauserv (repara descargas atascadas). Requiere administrador.",confirm:"Se detendrá Windows Update, se borrará la caché de descargas y el servicio se reiniciará. Requiere privilegios de administrador.\n\n¿Continuar?"},
  // v2.0.x: rescate avanzado (el catálogo del backend crece a 6 acciones).
  {accion:"purgar_ram_standby",titulo:"Purgar RAM standby",desc:"Limpia la memoria standby de Windows (NtSetSystemInformation) sin cerrar ninguna aplicación e informa de los MB liberados. Requiere administrador.",confirm:"Se purgará la caché de memoria standby para liberar RAM sin cerrar aplicaciones.\n\nRequiere privilegios de administrador.\n\n¿Continuar?"},
  {accion:"reparar_sistema",titulo:"Reparar sistema (DISM + SFC)",desc:"Ejecuta DISM /RestoreHealth y SFC /scannow en segundo plano (20-40 min). El progreso se sigue en «Mantenimiento y reparación de Windows». Requiere administrador.",confirm:"Se ejecutará la reparación de la imagen de Windows con DISM y un análisis de archivos del sistema con SFC, en segundo plano (puede tardar 20-40 min).\n\nSigue el progreso en la tarjeta «Mantenimiento y reparación de Windows».\n\nRequiere privilegios de administrador.\n\n¿Continuar?"}
];
// i18n (v2.0.x): catálogo mantenimiento/rescate mapeado por clave estable
// (accion). Los arrays conservan las etiquetas crudas (datos) y se traducen
// SOLO en el render mediante catTxt/mantLabel.
const MANT_RESCATE_I18N={
  sfc:{t:"mrc_sfc_t",d:"mrc_sfc_d"},
  dism_check:{t:"mrc_dism_check_t",d:"mrc_dism_check_d"},
  dism_scan:{t:"mrc_dism_scan_t",d:"mrc_dism_scan_d"},
  dism_restore:{t:"mrc_dism_restore_t",d:"mrc_dism_restore_d"},
  reiniciar_explorer:{t:"mrc_reiniciar_explorer_t",d:"mrc_reiniciar_explorer_d",c:"mrc_reiniciar_explorer_c"},
  reiniciar_audio:{t:"mrc_reiniciar_audio_t",d:"mrc_reiniciar_audio_d",c:"mrc_reiniciar_audio_c"},
  limpiar_cache_iconos:{t:"mrc_limpiar_cache_iconos_t",d:"mrc_limpiar_cache_iconos_d",c:"mrc_limpiar_cache_iconos_c"},
  purgar_windows_update:{t:"mrc_purgar_windows_update_t",d:"mrc_purgar_windows_update_d",c:"mrc_purgar_windows_update_c"},
  purgar_ram_standby:{t:"mrc_purgar_ram_standby_t",d:"mrc_purgar_ram_standby_d",c:"mrc_purgar_ram_standby_c"},
  reparar_sistema:{t:"mrc_reparar_sistema_t",d:"mrc_reparar_sistema_d",c:"mrc_reparar_sistema_c"}
};
function catTxt(obj,campo){
  const m=obj&&MANT_RESCATE_I18N[obj.accion];
  // El mapa usa claves cortas (t/d/c); los renders piden "titulo"/"desc"/"confirm".
  const k=m&&(campo==="titulo"?m.t:campo==="desc"?m.d:campo==="confirm"?m.c:null);
  return k?TR(k):((obj&&obj[campo])||"");
}
function mantLabel(est){
  const acc=est&&est.accion;
  let m=acc&&MANT_RESCATE_I18N[acc];
  if(!m&&est&&est.etiqueta){
    const t=MANT_TAREAS.find(x=>x.titulo===est.etiqueta)||RESCATE_ACCIONES.find(x=>x.titulo===est.etiqueta);
    if(t)m=MANT_RESCATE_I18N[t.accion];
  }
  const k=m&&m.t;
  return k?TR(k):((est&&(est.etiqueta||est.accion))||TR("tarea"));
}
// Fecha legible de un evento crítico («12/12/2026, 04:04»); sin fecha válida
// se muestra la cadena original (o «—»).
function fmtFechaEvento(iso){
  const t=Date.parse(String(iso||"").replace(" ","T"));
  if(!isFinite(t))return String(iso||"")||"—";
  const d=new Date(t);
  const pad=(n)=>String(n).padStart(2,"0");
  return pad(d.getDate())+"/"+pad(d.getMonth()+1)+"/"+d.getFullYear()+", "+pad(d.getHours())+":"+pad(d.getMinutes());
}
async function cargarDiagnostico(){
  SISTEMA.cargandoDiag=true; renderTabs();
  try{ SISTEMA.diag=await apiGet("/api/sistema/diagnostico",90000); }
  catch(err){ SISTEMA.diag={ok:false,error:String(err&&err.message?err.message:err)}; }
  finally{ SISTEMA.cargandoDiag=false; renderTabs(); }
}
function campoDiagHtml(etiqueta,valor){
  return '<div class="diag-campo"><div class="diag-campo-etiq">'+esc(etiqueta)+'</div><div class="diag-campo-valor">'+esc(valor)+"</div></div>";
}
// Tarjeta «Estado rápido del sistema»: barra de RAM con %, GB usados/total,
// tiempo encendido, edición/build de Windows y tamaño de pagefile.sys.
function renderDiagCard(cont){
  const d=SISTEMA.diag;
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="tarjetaDiag";
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("diag_title") + '</h2></div>'+
    '<div class="sistema-cab-der"><button class="btn btn-mini" id="diagActualizar">' + TR("gaming_btn") + '</button></div></div>';
  if(SISTEMA.cargandoDiag&&!d){
    h+='<div class="subtitulo" style="margin:10px 0 0">' + TR("diag_loading") + '</div>';
  }else if(!d||d.ok===false){
    h+='<div class="sistema-estado error">' + TR("diag_err")+esc((d&&d.error)||TR("error_desconocido"))+"</div>";
  }else{
    const r=d.resumen||{};
    const pct=Math.max(0,Math.min(100,Number(r.ram_pct)||0));
    const gb=(b)=>fmtBytes(b);
    const build=r.so_build?(r.so_version?r.so_build+" ("+r.so_version+")":r.so_build):"—";
    h+='<div class="diag-ram">'+
        '<div class="diag-ram-cab"><span class="diag-campo-etiq">' + TR("diag_ram") + '</span><span class="diag-ram-pct">'+pct+"%</span></div>"+
        '<div class="barra diag-barra"><div class="diag-relleno" style="width:'+pct+'%"></div></div>'+
        '<div class="diag-ram-det">'+esc(gb(r.ram_usada||0)+TR("usados_de")+gb(r.ram_total||0))+"</div>"+
       "</div>";
    // v1.7.x: barra de carga de CPU (GetSystemTimes, dos muestras) y nº de
    // procesos activos; solo se muestra lo que el servidor pudo leer.
    const cpu=r.cpu||{};
    const cpuPct=(_numValido(cpu.pct))?Math.max(0,Math.min(100,Number(cpu.pct))):null;
    if(cpuPct!==null){
      const det=(cpu.nucleos?cpu.nucleos+TR("nucleos_logicos"):"")+
                TR("carga_instantanea");
      h+='<div class="diag-ram">'+
          '<div class="diag-ram-cab"><span class="diag-campo-etiq">' + TR("carga_cpu") + '</span><span class="diag-ram-pct">'+cpuPct+"%</span></div>"+
          '<div class="barra diag-barra"><div class="diag-relleno" style="width:'+cpuPct+'%"></div></div>'+
          '<div class="diag-ram-det">'+esc(det)+"</div>"+
         "</div>";
    }
    h+='<div class="diag-campos">'+
       campoDiagHtml(TR("encendido"),r.uptime||"—")+
       campoDiagHtml(TR("sistema"),r.so_edicion||"—")+
       campoDiagHtml("Build",build)+
       campoDiagHtml("Pagefile",_numValido(r.pagefile_bytes)?gb(r.pagefile_bytes):"—")+
       campoDiagHtml(TR("procesos_campo"),_numValido(r.procesos)?r.procesos:"—")+
       "</div>";
    // v1.6.0: hardware leído del Registro (CPU/GPU/modelo del equipo); solo
    // se muestra lo que el servidor pudo leer («»/[] se omiten).
    const hw=r.hardware||{};
    const hwCampos=[];
    if(hw.cpu)hwCampos.push(campoDiagHtml("CPU",hw.cpu));
    if(hw.gpu&&hw.gpu.length)hwCampos.push(campoDiagHtml("GPU",hw.gpu.join(", ")));
    if(hw.modelo_equipo)hwCampos.push(campoDiagHtml(TR("equipo"),hw.modelo_equipo));
    if(hwCampos.length)h+='<div class="diag-campos">'+hwCampos.join("")+"</div>";
    // v1.6.0: batería de laptop — solo si el equipo tiene batería.
    // v2.2 lote 9: detalle de salud (powercfg) cuando el backend lo aporta.
    const bat=r.bateria;
    if(bat&&bat.presente===true){
      const estado=bat.cargando?TR("cargando"):(bat.ahorro_energia?TR("ahorro_de_energia"):TR("descargando"));
      const pct=(_numValido(bat.porcentaje))?bat.porcentaje+"%":TR("pct_desconocido");
      let valorTxt=esc(pct+" · "+estado);
      if(_numValido(bat.salud_pct)){
        const partes=[TR("bat_salud")+" "+bat.salud_pct+"%"];
        if(_numValido(bat.capacidad_actual_mwh)&&_numValido(bat.capacidad_diseno_mwh))partes.push(fmtEntero(bat.capacidad_actual_mwh)+"/"+fmtEntero(bat.capacidad_diseno_mwh)+" mWh");
        if(_numValido(bat.ciclos))partes.push(fmtEntero(bat.ciclos)+" "+TR("bat_ciclos"));
        valorTxt+=" · "+esc(partes.join(" · "));
      }
      h+='<div class="diag-bateria"><span class="diag-campo-etiq">' + TR("bateria") + '</span> '+
         '<span class="diag-bateria-valor">'+valorTxt+"</span></div>";
    }
  }
  t.innerHTML=h;
  cont.appendChild(t);
  const b=$("diagActualizar");
  if(b)b.addEventListener("click",()=>{ SISTEMA.msgDiag=null; cargarDiagnostico(); });
}
// Tarjeta «Visor de errores críticos (BSOD / TDR / Kernel-Power)»: filas con
// badge de severidad, fecha legible, categoría, explicación y mensaje
// truncado. Estado vacío exacto: «Sin errores críticos recientes».
const EV_CAT_KEYS={"Kernel-Power":"ev_cat_kernelpower","Error crítico del sistema":"ev_cat_error_critico","Reinicio del driver de pantalla (TDR)":"ev_cat_tdr","Apagado inesperado":"ev_cat_apagado","Evento del sistema":"ev_cat_sistema"};
const EV_EXP_KEYS={"El equipo se reinició de forma inesperada: corte de energía, apagado forzado o pánico sin volcado.":"ev_exp_41","Fallo crítico registrado (BSOD/BugCheck o informe de error de Windows).":"ev_exp_1001","El driver de pantalla dejó de responder y Windows lo reinició (TDR): la pantalla parpadeó o se congeló un instante.":"ev_exp_4101","El registro de eventos indica que el sistema se apagó de forma inesperada.":"ev_exp_6008","Evento crítico registrado en el visor de eventos.":"ev_exp_default"};
function evSevTxt(v){const x=v||"crítica";return x==="crítica"?TR("ev_sev_critica"):(x==="advertencia"?TR("ev_sev_advertencia"):x);}
function evCatTxt(v){const x=v||"";const k=EV_CAT_KEYS[x];return k?TR(k):x;}
function evExpTxt(v){const x=v||"";const k=EV_EXP_KEYS[x];return k?TR(k):x;}
function renderErroresCard(cont){
  const d=SISTEMA.diag;
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="tarjetaErrores";
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("ev_title") + '</h2></div></div>'+
    '<div class="subtitulo" style="margin:4px 0 0">' + TR("ev_sub") + '</div>';
  if(SISTEMA.cargandoDiag&&!d){
    h+='<div class="subtitulo" style="margin:10px 0 0">' + TR("ev_loading") + '</div>';
  }else if(!d||d.ok===false){
    h+='<div class="sistema-estado error">' + TR("ev_err")+esc((d&&d.error)||TR("error_desconocido"))+"</div>";
  }else{
    const evs=d.eventos||[];
    if(!evs.length){
      h+='<div class="diag-evento-vacio">' + TR("ev_empty") + '</div>';
    }else{
      for(const e of evs){
        const crit=(e.severidad||"crítica")==="crítica";
        h+='<div class="diag-evento">'+
            '<div class="diag-evento-cab"><span class="badge '+(crit?"badge-err":"badge-warn")+'">'+esc(evSevTxt(e.severidad))+"</span>"+
            '<span class="diag-evento-fecha">'+esc(fmtFechaEvento(e.fecha_iso))+"</span>"+
            '<span class="diag-evento-cat">'+esc(evCatTxt(e.categoria))+"</span></div>"+
            '<div class="diag-evento-exp">'+esc(evExpTxt(e.explicacion))+"</div>"+
            (e.mensaje?'<div class="diag-evento-msg" title="'+esc(e.mensaje)+'">'+esc(e.mensaje)+"</div>":"")+
           "</div>";
      }
    }
  }
  t.innerHTML=h;
  cont.appendChild(t);
}
// Tarjeta «Acciones rápidas de rescate»: los 4 botones del catálogo cerrado
// con descripción breve; cada uno pide confirmación y muestra el resultado en
// SISTEMA.msgRescate (aviso verde/ámbar reutilizando .sistema-estado).
function renderRescateCard(cont){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="tarjetaRescate";
  const cab=document.createElement("div"); cab.className="sistema-cab";
  const izq=document.createElement("div"); izq.className="sistema-cab-izq";
  const h2=document.createElement("h2"); h2.textContent=TR("acciones_rapidas_de_rescate");
  izq.appendChild(h2); cab.appendChild(izq);
  t.appendChild(cab);
  const sub=document.createElement("div"); sub.className="subtitulo";
  sub.textContent=TR("recuperaciones_rapidas_para_fallos_comunes_cada");
  t.appendChild(sub);
  if(SISTEMA.msgRescate){
    const m=document.createElement("div");
    m.className="sistema-estado"+(SISTEMA.msgRescate.charAt(0)==="⚠"?" error":"");
    m.textContent=SISTEMA.msgRescate; t.appendChild(m);
  }
  for(const a of RESCATE_ACCIONES){
    const fila=document.createElement("div"); fila.className="rescate-fila";
    const info=document.createElement("div"); info.className="rescate-info";
    const tit=document.createElement("div"); tit.className="rescate-titulo"; tit.textContent=catTxt(a,"titulo");
    const desc=document.createElement("div"); desc.className="rescate-desc"; desc.textContent=catTxt(a,"desc");
    info.appendChild(tit); info.appendChild(desc);
    const btn=document.createElement("button"); btn.className="btn btn-mini";
    btn.dataset.rescate=a.accion;
    btn.textContent=SISTEMA.ocupadoRescate===a.accion?TR("ejecutando"):TR("ejecutar");
    btn.disabled=!!SISTEMA.ocupadoRescate;
    btn.addEventListener("click",()=>ejecutarRescate(a.accion,btn));
    fila.appendChild(info); fila.appendChild(btn);
    t.appendChild(fila);
  }
  cont.appendChild(t);
}
async function ejecutarRescate(accion,btn){
  if(SISTEMA.ocupadoRescate)return;
  const def=RESCATE_ACCIONES.find(x=>x.accion===accion);
  if(!def)return;
  if(!window.confirm(catTxt(def,"confirm")))return;
  SISTEMA.ocupadoRescate=accion;
  if(btn){ btn.disabled=true; btn.textContent=TR("ejecutando"); }
  try{
    const r=await api("/api/sistema/rescate",{accion});
    // v2.2 lote 7: el `codigo` estructurado del rescate (explorer_reiniciado/
    // explorer_no_relanzado/audio_requiere_admin/audio_reinicio_fallido) se
    // traduce con `be_*`; fallback limpio a `mensaje`/`error`.
    SISTEMA.msgRescate=(r.ok?"✓ ":TR("k"))+((r.mensaje||r.error)?traducirBackend(r,r.mensaje||r.error||""):"");
    // v2.0.x: DISM+SFC corre en segundo plano bajo el estado de mantenimiento:
    // se retoma el sondeo para que la tarjeta «Mantenimiento» muestre el progreso.
    if(accion==="reparar_sistema"&&r.ok)consultarMantEstado();
  }catch(err){
    SISTEMA.msgRescate=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    SISTEMA.ocupadoRescate=null;
    if(TAB==="sistema")renderTabs();
  }
}
// ---- v2.0.x: Estado gaming (solo lectura) ------------------------------------
// GET /api/sistema/estado_gaming: badges de solo lectura del estado gaming del
// equipo — Modo Juego (HKCU AutoGameModeEnabled), HAGS (HKLM HwSchMode) y
// VBS / Aislamiento de núcleo (Win32_DeviceGuard). Las acciones de corrección
// viven en «Ajustes de Windows 11» (tweaks) y en el Centro de Rescate.
async function cargarGaming(){
  if(SISTEMA.cargandoGaming)return;
  SISTEMA.cargandoGaming=true;
  try{ SISTEMA.gaming=await apiGet("/api/sistema/estado_gaming",40000); }
  catch(err){ SISTEMA.gaming={ok:false,error:String(err&&err.message?err.message:err)}; }
  finally{ SISTEMA.cargandoGaming=false; if(TAB==="sistema")renderTabs(); }
}
// Etiqueta/badge de un bloque gaming: «activado»=verde, «desactivado»/otro=gris,
// «habilitado_sin_ejecutar» y estados raros=aviso ámbar.
function gamingBadgeHtml(etiqueta,info){
  const est=(info&&info.estado)||"desconocido";
  let cls="badge-muted",txt=t("estado_desconocido");
  if(est==="activado"){cls="badge-ok";txt=t("estado_activado");}
  else if(est==="desactivado"){cls="badge-muted";txt=t("estado_desactivado");}
  else if(est==="habilitado_sin_ejecutar"){cls="badge-warn";txt=t("estado_habilitado_sin_ejecutar");}
  let det="";
  if(est==="activado"&&etiqueta===TR("hags"))det=TR("programacion_de_gpu_por_hardware_hwschmode_2");
  else if(est==="habilitado_sin_ejecutar"&&etiqueta===TR("vbs_aislamiento_de_nucleo"))det=TR("proteccion_basada_en_virtualizacion_lista_pero_i");
  return '<div class="gaming-campo"><span class="gaming-etiq">'+esc(etiqueta)+
    '</span><span class="badge '+cls+'">'+esc(txt)+'</span>'+
    (det?'<span class="gaming-det">'+esc(det)+"</span>":"")+"</div>";
}
function renderGamingCard(cont){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="tarjetaGaming";
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>'+esc(TR("gaming_estado"))+'</h2></div>'+
    '<div class="sistema-cab-der"><button class="btn btn-mini" id="gamingActualizar">' + esc(TR("gaming_btn"))+'</button></div></div>'+
    '<div class="subtitulo">' + TR("gaming_sub") + '</div>';
  const g=SISTEMA.gaming;
  if(SISTEMA.cargandoGaming&&!g){
    h+='<div class="subtitulo">'+esc(TR("gaming_consultando"))+'</div>';
  }else if(!g||g.ok===false){
    h+='<div class="sistema-estado error">' + TR("gaming_err")+esc((g&&g.error)||TR("error_desconocido"))+"</div>";
  }else{
    h+='<div class="gaming-grid">'+
       gamingBadgeHtml(TR("modo_juego"),g.modo_juego)+
       gamingBadgeHtml(TR("hags"),g.hags)+
       gamingBadgeHtml(TR("vbs_aislamiento_de_nucleo"),g.vbs)+
       "</div>";
  }
  t.innerHTML=h;
  cont.appendChild(t);
  const b=$("gamingActualizar");
  if(b)b.addEventListener("click",()=>{ SISTEMA.gaming=null; cargarGaming(); });
}
// ---- v1.5.0: Reporte exportable, Monitor de procesos/RAM y Servicios clave --
function urlReporteDiagnostico(formato,privacidad,nota){
  const fmt=String(formato||"html").trim().toLowerCase();
  let url="/api/sistema/reporte?formato="+encodeURIComponent(fmt)+"&privacidad="+(privacidad?"1":"0");
  // v1.6.0: nota breve opcional del problema (el core la trunca a 400).
  const n=String(nota||"").trim();
  if(n)url+="&nota="+encodeURIComponent(n);
  return url;
}
async function descargarReporteDiagnostico(formato,btn){
  if(SISTEMA.ocupadoReporte)return;
  const fmt=String(formato||"html").trim().toLowerCase();
  const txtOrig=btn?btn.textContent:"";
  SISTEMA.ocupadoReporte=fmt;
  if(btn){ btn.disabled=true; btn.textContent=TR("prog_generando"); }
  try{
    const url=urlReporteDiagnostico(fmt,SISTEMA.reportePrivacidad,SISTEMA.reporteNota);
    const r=await fetch(url);
    if(!r.ok){
      let msg=TR("no_se_pudo_generar_el_reporte_http")+r.status+")";
      try{ const j=JSON.parse(await r.text()); if(j&&j.error)msg=j.error; }catch(e){}
      throw new Error(msg);
    }
    const blob=await r.blob();
    let nombre="dstforge_diagnostico."+fmt;
    const cd=String((r.headers&&r.headers.get?r.headers.get("Content-Disposition"):"")||"");
    const m=/filename="?([^";]+)"?/.exec(cd);
    if(m)nombre=m[1];
    const a=document.createElement("a");
    if(typeof URL!=="undefined"&&URL.createObjectURL)a.href=URL.createObjectURL(blob);
    a.download=nombre;
    document.body.appendChild(a); a.click();
    if(a.remove)a.remove();
    if(typeof URL!=="undefined"&&URL.revokeObjectURL&&a.href){
      const href=a.href;
      setTimeout(()=>{ try{ URL.revokeObjectURL(href); }catch(e){} },2000);
    }
    SISTEMA.msgReporte="\u2713 "+TR("reporte_exportado")+nombre+")"+(SISTEMA.reportePrivacidad?TR("modo_privacidad_suf"):".");
  }catch(err){
    SISTEMA.msgReporte=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    SISTEMA.ocupadoReporte=null;
    if(btn){ btn.disabled=false; btn.textContent=txtOrig; }
    if(TAB==="sistema")renderTabs();
  }
}
function renderReporteCard(cont){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="tarjetaReporte";
  const cab=document.createElement("div"); cab.className="sistema-cab";
  const izq=document.createElement("div"); izq.className="sistema-cab-izq";
  const h2=document.createElement("h2"); h2.textContent=TR("reporte_de_diagnostico_exportable");
  izq.appendChild(h2); cab.appendChild(izq); t.appendChild(cab);

  const sub=document.createElement("div"); sub.className="subtitulo";
  sub.textContent=TR("genera_un_resumen_completo_hardware_s_m_a_r_t_nv");
  t.appendChild(sub);

  // v1.6.0: nota breve opcional del problema: se adjunta a la exportación
  // (?nota=...), se trunca a 400 caracteres y se muestra destacada en la
  // cabecera del reporte (escapada contra XSS en el backend).
  const filaNota=document.createElement("div"); filaNota.className="barra-seleccion";
  const lblNota=document.createElement("label"); lblNota.className="alm-lbl";
  const inpNota=document.createElement("input"); inpNota.type="text"; inpNota.id="inpReporteNota";
  inpNota.className="alm-input"; inpNota.maxLength=400;
  inpNota.placeholder=TR("nota_breve_del_problema_opcional");
  inpNota.value=String(SISTEMA.reporteNota||"");
  inpNota.addEventListener("input",()=>{
    SISTEMA.reporteNota=inpNota.value.slice(0,400);
    for(const b of document.querySelectorAll("#tarjetaReporte [data-formato]")){
      b.dataset.url=urlReporteDiagnostico(b.dataset.formato,SISTEMA.reportePrivacidad,SISTEMA.reporteNota);
    }
  });
  lblNota.appendChild(inpNota); filaNota.appendChild(lblNota);
  t.appendChild(filaNota);

  if(SISTEMA.msgReporte){
    const est=document.createElement("div");
    est.className="sistema-estado"+(SISTEMA.msgReporte.charAt(0)==="\u26a0"?" error":"");
    est.textContent=SISTEMA.msgReporte;
    t.appendChild(est);
  }

  const barra=document.createElement("div"); barra.className="reporte-controles";
  const lbl=document.createElement("label"); lbl.className="reporte-priv-label";
  const chk=document.createElement("input"); chk.type="checkbox"; chk.id="chkReportePrivacidad";
  chk.checked=!!SISTEMA.reportePrivacidad;
  const txtChk=document.createElement("span");
  txtChk.textContent=TR("modo_privacidad_ocultar_usuario_equipo_ip_public");
  lbl.appendChild(chk); lbl.appendChild(txtChk);
  barra.appendChild(lbl);

  const btns=document.createElement("div"); btns.className="reporte-botones";
  const enlaces=[];
  for(const [fmt,etiq] of [["html",TR("exportar")+" HTML"],["json",TR("exportar")+" JSON"],["zip",TR("exportar")+" ZIP"]]){
    const b=document.createElement("button"); b.type="button"; b.className="btn btn-mini";
    b.dataset.formato=fmt;
    b.dataset.url=urlReporteDiagnostico(fmt,SISTEMA.reportePrivacidad,SISTEMA.reporteNota);
    b.disabled=!!SISTEMA.ocupadoReporte;
    b.textContent=SISTEMA.ocupadoReporte===fmt?TR("prog_generando"):etiq;
    b.addEventListener("click",()=>descargarReporteDiagnostico(fmt,b));
    enlaces.push(b);
    btns.appendChild(b);
  }
  chk.addEventListener("change",()=>{
    SISTEMA.reportePrivacidad=!!chk.checked;
    for(const b of enlaces){
      b.dataset.url=urlReporteDiagnostico(b.dataset.formato,SISTEMA.reportePrivacidad,SISTEMA.reporteNota);
    }
  });
  barra.appendChild(btns);
  t.appendChild(barra);
  cont.appendChild(t);
}

function detenerAutoProcesos(){
  if(SISTEMA.procTimer){
    clearInterval(SISTEMA.procTimer);
    SISTEMA.procTimer=null;
  }
  SISTEMA.autoProcesos=false;
}
function configurarAutoProcesos(activo){
  if(!activo){
    detenerAutoProcesos();
    return;
  }
  if(SISTEMA.procTimer)clearInterval(SISTEMA.procTimer);
  SISTEMA.autoProcesos=true;
  SISTEMA.procTimer=setInterval(()=>{
    if(TAB!=="sistema"){ detenerAutoProcesos(); return; }
    if(!SISTEMA.cargandoProcesos&&!SISTEMA.ocupadoProceso)cargarProcesos(true);
  },3000);
}
async function cargarProcesos(silencioso){
  if(SISTEMA.cargandoProcesos)return;
  SISTEMA.cargandoProcesos=true;
  if(!silencioso&&TAB==="sistema")renderTabs();
  try{
    const url="/api/sistema/procesos?limite=25&agrupar="+(SISTEMA.agruparProcesos?"1":"0");
    const r=await apiGet(url,30000);
    if(r&&Array.isArray(r.procesos)){
      SISTEMA.procesos=r;
    }else if(r&&r.ok===false){
      SISTEMA.procesos={ok:false,procesos:[],error:r.error||TR("error_desconocido")};
    }else{
      SISTEMA.procesos={ok:true,procesos:[],total_procesos:0,asistente_ram:null};
    }
  }catch(err){
    SISTEMA.procesos={ok:false,procesos:[],error:String(err&&err.message?err.message:err)};
  }finally{
    SISTEMA.cargandoProcesos=false;
    if(TAB==="sistema")renderTabs();
  }
}
async function ejecutarTerminarProceso(opciones,etiquetaConfirm,btn){
  if(SISTEMA.ocupadoProceso)return;
  const msg=TR("se_cerrara_forzosamente")+etiquetaConfirm+TR("guarda_cualquier_trabajo_sin_guardar_antes_de_co");
  if(!window.confirm(msg))return;
  const clave=String(opciones.nombre||opciones.pid||"proc");
  SISTEMA.ocupadoProceso=clave;
  if(btn){ btn.disabled=true; btn.textContent=TR("cerrando"); }
  try{
    const r=await api("/api/sistema/procesos/terminar",opciones);
    SISTEMA.msgProcesos=(r.ok?"\u2713 ":TR("k"))+(r.mensaje||r.error||TR("proceso_finalizado"));
    await cargarProcesos(true);
  }catch(err){
    SISTEMA.msgProcesos=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    SISTEMA.ocupadoProceso=null;
    if(TAB==="sistema")renderTabs();
  }
}
// v1.6.0: perfil reversible «Modo Juego / IA»: cambia el plan de energía
// usando el endpoint existente de Ajustes (POST /api/ajustes/energia/plan).
// Si el plan GUID no existe en el equipo (portátiles recortados) se avisa
// sin romper nada; «Volver a Equilibrado» revierte al plan por defecto.
async function cambiarPlanModoJuego(guid,activar,btn){
  if(SISTEMA.ocupadoModoJuego)return;
  SISTEMA.ocupadoModoJuego=true;
  if(btn){ btn.disabled=true; btn.textContent=activar?TR("prog_activando"):TR("prog_revirtiendo"); }
  SISTEMA.msgProcesos=null;
  if(TAB==="sistema")renderTabs();
  try{
    const r=await api("/api/ajustes/energia/plan",{guid});
    if(r.ok){
      SISTEMA.modoJuego=!!activar;
      SISTEMA.msgProcesos=(activar
        ?TR("modo_juego_ia_activado_plan_alto_rendimiento_app")
        :TR("plan_equilibrado_restaurado_modo_juego_ia_desact"));
    }else{
      SISTEMA.msgProcesos=TR("k")+(r.mensaje||r.error||TR("no_se_pudo_cambiar_el_plan_de_energia"));
    }
  }catch(err){
    SISTEMA.msgProcesos=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    SISTEMA.ocupadoModoJuego=null;
    if(TAB==="sistema")renderTabs();
  }
}
function renderProcesosCard(cont){
  const datos=SISTEMA.procesos;
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="tarjetaProcesos";

  const cab=document.createElement("div"); cab.className="sistema-cab";
  const izq=document.createElement("div"); izq.className="sistema-cab-izq";
  const h2=document.createElement("h2"); h2.textContent=TR("proc_mon_title");
  izq.appendChild(h2);
  if(datos&&datos.ok&&_numValido(datos.total_procesos)&&datos.total_procesos>0){
    const cnt=document.createElement("span"); cnt.className="sistema-contador";
    cnt.textContent=fmtNum(datos.total_procesos)+TR("procesos_activos_suf");
    izq.appendChild(cnt);
  }
  cab.appendChild(izq);

  const der=document.createElement("div"); der.className="sistema-cab-der proc-controles";
  const lblAgr=document.createElement("label"); lblAgr.className="proc-chk-label";
  const chkAgr=document.createElement("input"); chkAgr.type="checkbox"; chkAgr.id="chkProcAgrupar";
  chkAgr.checked=!!SISTEMA.agruparProcesos;
  chkAgr.addEventListener("change",()=>{
    SISTEMA.agruparProcesos=!!chkAgr.checked;
    cargarProcesos(false);
  });
  const spAgr=document.createElement("span"); spAgr.textContent=TR("agrupar_por_app");
  lblAgr.appendChild(chkAgr); lblAgr.appendChild(spAgr);

  const lblAuto=document.createElement("label"); lblAuto.className="proc-chk-label";
  const chkAuto=document.createElement("input"); chkAuto.type="checkbox"; chkAuto.id="chkProcAuto";
  chkAuto.checked=!!SISTEMA.autoProcesos;
  chkAuto.addEventListener("change",()=>{
    configurarAutoProcesos(!!chkAuto.checked);
  });
  const spAuto=document.createElement("span"); spAuto.textContent=TR("auto_actualizar_3s");
  lblAuto.appendChild(chkAuto); lblAuto.appendChild(spAuto);

  const btnAct=document.createElement("button"); btnAct.type="button";
  btnAct.className="btn btn-mini"; btnAct.id="procActualizar";
  btnAct.disabled=!!SISTEMA.cargandoProcesos;
  btnAct.textContent=SISTEMA.cargandoProcesos?TR("consultando"):TR("actualizar");
  btnAct.addEventListener("click",()=>{ SISTEMA.msgProcesos=null; cargarProcesos(false); });

  der.appendChild(lblAgr); der.appendChild(lblAuto); der.appendChild(btnAct);
  cab.appendChild(der);
  t.appendChild(cab);

  if(SISTEMA.msgProcesos){
    const est=document.createElement("div");
    est.className="sistema-estado"+(SISTEMA.msgProcesos.charAt(0)==="\u26a0"?" error":"");
    est.textContent=SISTEMA.msgProcesos;
    t.appendChild(est);
  }

  // Subpanel «Preparar RAM para IA / Juego»
  const asist=datos&&datos.ok&&datos.asistente_ram&&typeof datos.asistente_ram==="object"?datos.asistente_ram:null;
  if(asist&&_numValido(asist.ram_total_bytes)&&asist.ram_total_bytes>0){
    const box=document.createElement("div"); box.className="asistente-ram";
    const tit=document.createElement("div"); tit.className="asistente-ram-cab";
    const nom=document.createElement("span"); nom.className="asistente-ram-titulo";
    nom.textContent=TR("preparar_ram_para_ia_juego");
    const resTxt=document.createElement("span"); resTxt.className="asistente-ram-resumen";
    resTxt.textContent=TR("asist_ram_resumen",{
      disp:fmtBytes(asist.ram_disponible_bytes||0),
      rec:fmtBytes(asist.recuperable_bytes||0),
      libres:fmtBytes(asist.ram_disponible_estimada_bytes||asist.ram_disponible_bytes||0)});
    tit.appendChild(nom); tit.appendChild(resTxt);
    box.appendChild(tit);

    // v1.6.0: perfil reversible «Modo Juego / IA»: activa el plan de energía
    // de Alto Rendimiento (endpoint existente de Ajustes) y destaca las apps
    // cerrables de la lista para liberar RAM. «Volver a Equilibrado» revierte.
    const GUID_ALTO_RENDIMIENTO="8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
    const GUID_EQUILIBRADO="381b4222-f694-41f0-9685-ff5bb260df2e";
    const ctrlModo=document.createElement("div"); ctrlModo.className="asistente-ram-modo";
    const bJuego=document.createElement("button"); bJuego.type="button";
    bJuego.className="btn primario btn-mini"; bJuego.id="btnModoJuego";
    bJuego.disabled=!!SISTEMA.ocupadoModoJuego;
    bJuego.textContent=SISTEMA.modoJuego?TR("modo_juego_ia_activo"):TR("activar_modo_juego_ia");
    bJuego.addEventListener("click",()=>cambiarPlanModoJuego(GUID_ALTO_RENDIMIENTO,true,bJuego));
    const bEqui=document.createElement("button"); bEqui.type="button";
    bEqui.className="btn btn-mini"; bEqui.id="btnModoEquilibrado";
    bEqui.disabled=!!SISTEMA.ocupadoModoJuego;
    bEqui.textContent=TR("volver_equilibrado");
    bEqui.addEventListener("click",()=>cambiarPlanModoJuego(GUID_EQUILIBRADO,false,bEqui));
    ctrlModo.appendChild(bJuego); ctrlModo.appendChild(bEqui);
    box.appendChild(ctrlModo);
    if(SISTEMA.modoJuego){
      const notaModo=document.createElement("div"); notaModo.className="asistente-ram-nota";
      notaModo.textContent=TR("modo_juego_ia_activo_alto_rendimiento_las_apps_c");
      box.appendChild(notaModo);
    }

    const cands=Array.isArray(asist.candidatos)?asist.candidatos:[];
    if(!cands.length){
      const limpio=document.createElement("div"); limpio.className="asistente-ram-vacio";
      limpio.textContent=TR("no_se_detectaron_aplicaciones_pesadas_en_segundo");
      box.appendChild(limpio);
    }else{
      const lista=document.createElement("div"); lista.className="asistente-ram-lista";
      for(const c of cands){
        const item=document.createElement("div"); item.className="asistente-ram-item";
        if(SISTEMA.modoJuego)item.className+=" modo-juego-destacado";
        const info=document.createElement("span"); info.className="asistente-ram-app";
        info.textContent=(c.etiqueta||c.nombre)+" ("+fmtNum(c.instancias||1)+") \u2014 "+fmtBytes(c.ram_bytes||0);
        const bCerrar=document.createElement("button"); bCerrar.type="button";
        bCerrar.className="btn btn-mini";
        bCerrar.dataset.asistenteApp=String(c.nombre||"");
        bCerrar.disabled=!!SISTEMA.ocupadoProceso;
        bCerrar.textContent=SISTEMA.ocupadoProceso===c.nombre?TR("cerrando"):TR("cerrar");
        bCerrar.addEventListener("click",()=>ejecutarTerminarProceso({nombre:c.nombre},(c.etiqueta||c.nombre),bCerrar));
        item.appendChild(info); item.appendChild(bCerrar);
        lista.appendChild(item);
      }
      box.appendChild(lista);
    }
    t.appendChild(box);
  }

  if(SISTEMA.cargandoProcesos&&!datos){
    const p=document.createElement("div"); p.className="subtitulo"; p.style.margin="10px 0 0";
    p.textContent=TR("consultando_procesos");
    t.appendChild(p);
  }else if(!datos){
    const p=document.createElement("div"); p.className="subtitulo"; p.style.margin="10px 0 0";
    p.textContent=TR("pulsa_actualizar_para_inspeccionar_el_uso_de_ram");
    t.appendChild(p);
  }else if(datos.ok===false){
    const e=document.createElement("div"); e.className="sistema-estado error";
    e.textContent=TR("no_se_pudieron_leer_los_procesos")+(datos.error||TR("error_desconocido"));
    t.appendChild(e);
  }else{
    const procs=Array.isArray(datos.procesos)?datos.procesos:[];
    if(!procs.length){
      const p=document.createElement("div"); p.className="subtitulo"; p.style.margin="10px 0 0";
      p.textContent=TR("sin_procesos_para_mostrar");
      t.appendChild(p);
    }else{
      const tabla=document.createElement("table"); tabla.className="tabla-sistema tabla-procesos solo-avanzado";
      const thead=document.createElement("thead");
      const trh=document.createElement("tr");
      for(const [col,cls] of [[TR("proceso"),""],["RAM","num"],["CPU","num"],[datos.agrupado!==false?TR("instancias"):TR("pid"),"num"],[TR("accion"),"th-accion"]]){
        const th=document.createElement("th"); th.textContent=col;
        if(cls)th.className=cls;
        trh.appendChild(th);
      }
      thead.appendChild(trh); tabla.appendChild(thead);
      const tbody=document.createElement("tbody");
      for(const p of procs){
        const tr=document.createElement("tr");
        const tdNom=document.createElement("td"); tdNom.className="td-programa"; tdNom.textContent=p.nombre||"—";
        const tdRam=document.createElement("td"); tdRam.className="num"; tdRam.textContent=fmtBytes(p.ram_bytes||0);
        const tdCpu=document.createElement("td"); tdCpu.className="num"; tdCpu.textContent=(Number(p.cpu_pct)||0).toFixed(1)+"%";
        const tdInst=document.createElement("td"); tdInst.className="num";
        tdInst.textContent=datos.agrupado!==false?fmtNum(p.instancias||1):String(p.pid||"—");
        const tdAcc=document.createElement("td"); tdAcc.className="td-accion";
        if(p.protegido||p.terminable===false){
          const bdg=document.createElement("span"); bdg.className="badge badge-muted proc-badge-prot";
          bdg.textContent=TR("protegido");
          bdg.title=TR("proceso_critico_del_sistema_o_de_dstforge_no_se_pe");
          tdAcc.appendChild(bdg);
        }else{
          const btnF=document.createElement("button"); btnF.type="button";
          btnF.className="btn btn-mini";
          const usarNombre=datos.agrupado!==false&&(Number(p.instancias)||1)>1;
          const payload=usarNombre?{nombre:p.nombre}:{pid:p.pid};
          const etq=usarNombre?(p.nombre+" ("+p.instancias+TR("instancias")):(p.nombre+" (PID "+p.pid+")");
          btnF.dataset.procAccion=usarNombre?String(p.nombre):String(p.pid);
          btnF.disabled=!!SISTEMA.ocupadoProceso;
          btnF.textContent=TR("finalizar_proceso");
          btnF.addEventListener("click",()=>ejecutarTerminarProceso(payload,etq,btnF));
          tdAcc.appendChild(btnF);
        }
        tr.appendChild(tdNom); tr.appendChild(tdRam); tr.appendChild(tdCpu);
        tr.appendChild(tdInst); tr.appendChild(tdAcc);
        tbody.appendChild(tr);
      }
      tabla.appendChild(tbody);
      t.appendChild(tabla);
    }
  }
  cont.appendChild(t);
}

async function cargarServicios(){
  if(SISTEMA.cargandoServicios)return;
  SISTEMA.cargandoServicios=true;
  if(TAB==="sistema")renderTabs();
  try{
    const r=await apiGet("/api/sistema/servicios",30000);
    if(r&&Array.isArray(r.servicios)){
      SISTEMA.servicios=r;
    }else if(r&&r.ok===false){
      SISTEMA.servicios={ok:false,admin:false,servicios:[],error:r.error||TR("error_desconocido")};
    }else{
      SISTEMA.servicios={ok:true,admin:false,servicios:[]};
    }
  }catch(err){
    SISTEMA.servicios={ok:false,admin:false,servicios:[],error:String(err&&err.message?err.message:err)};
  }finally{
    SISTEMA.cargandoServicios=false;
    if(TAB==="sistema")renderTabs();
  }
}
async function ejecutarReiniciarServicio(nombre,etiqueta,btn){
  if(SISTEMA.ocupadoServicio)return;
  const msg=TR("se_reiniciara_el_servicio")+(etiqueta||nombre)+TR("close_paren_pfx")+nombre+TR("requiere_privilegios_de_administrador_reiniciar");
  if(!window.confirm(msg))return;
  SISTEMA.ocupadoServicio=nombre;
  if(btn){ btn.disabled=true; btn.textContent=TR("reiniciando"); }
  try{
    const r=await api("/api/sistema/servicios/reiniciar",{nombre});
    SISTEMA.msgServicios=(r.ok?"\u2713 ":TR("k"))+(r.mensaje||r.error||TR("servicio_reiniciado"));
    await cargarServicios();
  }catch(err){
    SISTEMA.msgServicios=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    SISTEMA.ocupadoServicio=null;
    if(TAB==="sistema")renderTabs();
  }
}
const SRV_LABEL_KEYS={Spooler:"srv_spooler",Audiosrv:"srv_audiosrv",WSearch:"srv_wsearch",wuauserv:"srv_wuauserv",Dnscache:"srv_dnscache",bthserv:"srv_bthserv"};
const SRV_ESTADO_KEYS={"En ejecución":"srv_en_ejecucion","Detenido":"srv_detenido","Pausado":"srv_pausado","Iniciando":"srv_iniciando","Deteniendo":"srv_deteniendo","Desconocido":"srv_desconocido"};
const SRV_NOTA_KEYS={Dnscache:"srv_nota_dnscache"};
function srvLabel(s){const k=s&&SRV_LABEL_KEYS[s.nombre];return k?TR(k):((s&&(s.etiqueta||s.nombre))||"");}
function srvEstado(s,activo){const es=s&&s.estado;const k=es&&SRV_ESTADO_KEYS[es];if(k)return TR(k);return es||(activo?TR("en_ejecucion"):TR("srv_detenido"));}
function srvNota(s){const k=s&&SRV_NOTA_KEYS[s.nombre];return k?TR(k):((s&&s.nota)||"");}
function renderServiciosCard(cont){
  const datos=SISTEMA.servicios;
  const t=document.createElement("section");
  t.className="tarjeta solo-avanzado"; t.id="tarjetaServicios";

  const cab=document.createElement("div"); cab.className="sistema-cab";
  const izq=document.createElement("div"); izq.className="sistema-cab-izq";
  const h2=document.createElement("h2"); h2.textContent=TR("servicios_clave_de_windows");
  izq.appendChild(h2); cab.appendChild(izq);
  const der=document.createElement("div"); der.className="sistema-cab-der";
  const btnAct=document.createElement("button"); btnAct.type="button";
  btnAct.className="btn btn-mini"; btnAct.id="serviciosActualizar";
  btnAct.disabled=!!SISTEMA.cargandoServicios;
  btnAct.textContent=SISTEMA.cargandoServicios?TR("consultando"):TR("actualizar");
  btnAct.addEventListener("click",()=>{ SISTEMA.msgServicios=null; cargarServicios(); });
  der.appendChild(btnAct); cab.appendChild(der);
  t.appendChild(cab);

  const sub=document.createElement("div"); sub.className="subtitulo";
  sub.textContent=TR("estado_en_vivo_y_reinicio_rapido_del_catalogo_se");
  t.appendChild(sub);

  if(datos&&datos.ok&&datos.admin===false){
    const av=document.createElement("div"); av.className="sistema-aviso";
    av.textContent=TR("sin_privilegios_de_administrador_puedes_consulta");
    t.appendChild(av);
  }
  if(SISTEMA.msgServicios){
    const est=document.createElement("div");
    est.className="sistema-estado"+(SISTEMA.msgServicios.charAt(0)==="\u26a0"?" error":"");
    est.textContent=SISTEMA.msgServicios;
    t.appendChild(est);
  }

  if(SISTEMA.cargandoServicios&&!datos){
    const p=document.createElement("div"); p.className="subtitulo"; p.style.margin="10px 0 0";
    p.textContent=TR("consultando_servicios");
    t.appendChild(p);
  }else if(!datos){
    const p=document.createElement("div"); p.className="subtitulo"; p.style.margin="10px 0 0";
    p.textContent=TR("pulsa_actualizar_para_consultar_el_estado_de_los");
    t.appendChild(p);
  }else if(datos.ok===false){
    const e=document.createElement("div"); e.className="sistema-estado error";
    e.textContent=TR("no_se_pudieron_consultar_los_servicios")+(datos.error||TR("error_desconocido"));
    t.appendChild(e);
  }else{
    const srvs=Array.isArray(datos.servicios)?datos.servicios:[];
    if(!srvs.length){
      const p=document.createElement("div"); p.className="subtitulo"; p.style.margin="10px 0 0";
      p.textContent=TR("sin_datos_de_servicios_clave");
      t.appendChild(p);
    }else{
      const lista=document.createElement("div"); lista.className="srv-lista";
      for(const s of srvs){
        const fila=document.createElement("div"); fila.className="srv-fila";
        const info=document.createElement("div"); info.className="srv-info";
        const cabFila=document.createElement("div"); cabFila.className="srv-fila-cab";
        const nom=document.createElement("span"); nom.className="srv-titulo";
        nom.textContent=srvLabel(s);
        const cod=document.createElement("span"); cod.className="srv-codigo";
        cod.textContent="("+s.nombre+")";
        const activo=String(s.estado||"").toLowerCase()==="running";
        const bdg=document.createElement("span");
        bdg.className="badge "+(activo?"badge-ok":"badge-warn");
        bdg.textContent=srvEstado(s,activo);
        cabFila.appendChild(nom); cabFila.appendChild(cod); cabFila.appendChild(bdg);
        info.appendChild(cabFila);

        const desc=document.createElement("div"); desc.className="srv-desc";
        const partesDesc=[];
        if(s.descripcion&&s.descripcion!==s.etiqueta)partesDesc.push(s.descripcion);
        if(s.tipo_inicio)partesDesc.push(TR("inicio")+s.tipo_inicio);
        if(s.nota)partesDesc.push(srvNota(s));
        desc.textContent=partesDesc.join(" \u00b7 ")||TR("servicio_del_sistema_windows");
        info.appendChild(desc);

        const btnR=document.createElement("button"); btnR.type="button";
        btnR.className="btn btn-mini";
        btnR.dataset.servicio=s.nombre;
        const bloqueado=(s.reiniciable===false)||(datos.admin===false)||!!SISTEMA.ocupadoServicio;
        btnR.disabled=bloqueado;
        if(s.reiniciable===false){
          btnR.textContent=TR("protegido");
          btnR.title=srvNota(s)||TR("windows_protege_el_reinicio_directo_de_este_serv");
        }else{
          btnR.textContent=SISTEMA.ocupadoServicio===s.nombre?TR("reiniciando"):TR("reiniciar");
          if(datos.admin===false)btnR.title=TR("requiere_ejecutar_dstforge_como_administrador");
          btnR.addEventListener("click",()=>ejecutarReiniciarServicio(s.nombre,s.etiqueta,btnR));
        }
        fila.appendChild(info); fila.appendChild(btnR);
        lista.appendChild(fila);
      }
      t.appendChild(lista);
    }
  }
  cont.appendChild(t);
}

function renderSistema(){
  const cont=$("contenido");
  // Orden de tarjetas (v1.7.x): permisos → diagnóstico → discos S.M.A.R.T. →
  // WinSAT → procesos/RAM → reporte → errores → rescate → inicio → servicios
  // → mantenimiento SFC/DISM.
  renderElevacionCard(cont);
  renderDiagCard(cont);
  renderSistemaDiscos(cont);
  cont.appendChild(renderWinSATCard());
  renderProcesosCard(cont);
  renderReporteCard(cont);
  renderErroresCard(cont);
  renderRescateCard(cont);
  renderGamingCard(cont);
  renderSistemaInicio(cont);
  renderSistemaTareas(cont);
  renderServiciosCard(cont);
  cont.appendChild(renderMantCard());
  // Carga diferida: solo si aún no se han cargado (evita repetir peticiones al
  // re-renderizar tras una acción). Los errores se guardan en el propio estado,
  // así que no producen bucles de reintento.
  if(!SISTEMA.diag&&!SISTEMA.cargandoDiag)cargarDiagnostico();
  if(!SISTEMA.inicio&&!SISTEMA.cargandoInicio)cargarInicio();
  if(!SISTEMA.tareas&&!SISTEMA.cargandoTareas)cargarTareas();
  if(!SISTEMA.discos&&!SISTEMA.cargandoDiscos)cargarDiscos();
  if(!SISTEMA.info&&!SISTEMA.cargandoInfo)cargarInfo();
  if(!SISTEMA.winsat&&!SISTEMA.cargandoWinsat)cargarWinSAT();
  if(!SISTEMA.gaming&&!SISTEMA.cargandoGaming)cargarGaming();
  // Si el estado conocido dice que hay tarea activa pero el polling no corre
  // (p. ej. se detuvo por un fallo de red), se retoma automáticamente.
  if(SISTEMA.mant&&SISTEMA.mant.activo&&!SISTEMA.pollTimer)iniciarPollMant();
  if(SISTEMA.winsatTarea&&SISTEMA.winsatTarea.activo&&!SISTEMA.winsatPollTimer)iniciarPollWinSAT();
}
// Al abrir la pestaña «Sistema»: carga inicial de diagnóstico/inicio/discos/
// procesos/servicios si falta y consulta del estado real de mantenimiento.
function alAbrirSistema(){
  if(!SISTEMA.diag&&!SISTEMA.cargandoDiag)cargarDiagnostico();
  if(!SISTEMA.inicio&&!SISTEMA.cargandoInicio)cargarInicio();
  if(!SISTEMA.tareas&&!SISTEMA.cargandoTareas)cargarTareas();
  if(!SISTEMA.discos&&!SISTEMA.cargandoDiscos)cargarDiscos();
  if(!SISTEMA.procesos&&!SISTEMA.cargandoProcesos)cargarProcesos(true);
  if(!SISTEMA.servicios&&!SISTEMA.cargandoServicios)cargarServicios();
  if(!SISTEMA.info&&!SISTEMA.cargandoInfo)cargarInfo();
  consultarMantEstado();
  if(!SISTEMA.winsat&&!SISTEMA.cargandoWinsat)cargarWinSAT();
  else consultarWinSATEstado();
  if(!SISTEMA.gaming&&!SISTEMA.cargandoGaming)cargarGaming();
}
// ---- Elevación UAC opcional (v1.6.0) ----------------------------------------
// Tarjeta discreta que SOLO aparece cuando GET /api/info indica que el proceso
// NO se ejecuta como administrador (inf.admin === false). El botón pide
// confirmación y llama a POST /api/sistema/elevar: el servidor relanza DSTForge
// elevado con ShellExecuteW("runas"); si el usuario cancela el aviso de UAC
// Windows, la respuesta lleva relanzado=false y la app sigue funcionando.
function renderElevacionCard(cont){
  const inf=SISTEMA.info;
  if(!inf||inf.admin!==false)return;
  const t=document.createElement("section");
  t.className="tarjeta elevacion-tarjeta"; t.id="tarjetaElevar";
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("admin_perm_title") + '</h2></div>'+
    '<div class="sistema-cab-der"><button class="btn btn-mini" id="btnElevar"'+(SISTEMA.elevando?" disabled":"")+">" + TR("reiniciar_admin_btn") + "</button></div></div>"+
    '<div class="subtitulo" style="margin:6px 0 0">' + TR("admin_std_note") + '</div>';
  if(SISTEMA.msgElevar&&SISTEMA.msgElevar.mensaje){
    h+='<div class="sistema-estado'+(SISTEMA.msgElevar.ok?"":" error")+'" style="margin-top:8px">'+esc(SISTEMA.msgElevar.mensaje)+"</div>";
  }
  t.innerHTML=h;
  cont.appendChild(t);
  const b=$("btnElevar");
  if(b)b.addEventListener("click",elevarSistema);
}
async function elevarSistema(){
  if(SISTEMA.elevando)return;
  const pregunta=TR("reiniciar_dstforge_como_administrador_se_abrira_el");
  const seguro=(!window.confirm)||window.confirm(pregunta);
  if(!seguro)return;
  SISTEMA.elevando=true; SISTEMA.msgElevar=null; renderTabs();
  try{
    SISTEMA.msgElevar=await api("/api/sistema/elevar",{});
  }catch(err){
    SISTEMA.msgElevar={ok:false,mensaje:String(err&&err.message?err.message:err)};
  }finally{ SISTEMA.elevando=false; renderTabs(); }
}
// v2.0.x: el estado de administrador lo pinta el FRONTEND (el servidor ya no
// inyecta «Modo administrador» en el HTML): GET /api/info devuelve
// admin/es_admin (TokenElevation unificado). es_admin===true → insignia
// compacta «Administrador» (solo lectura); es_admin===false → botón clicable
// «Modo administrador» que relanza DSTForge elevado (POST /api/sistema/elevar).
function pintarAdminTopbar(){
  const z=$("topbarAdmin");
  if(!z)return;
  const inf=SISTEMA.info;
  const admin=(inf&&inf.es_admin!=null)?inf.es_admin:(inf?inf.admin:null);
  z.innerHTML="";
  if(admin==null)return; // sin dato de permisos: no se pinta nada
  if(admin===true){
    const b=document.createElement("span");
    b.className="badge badge-admin-on";
    b.title=t("admin_badge_tip");
    b.textContent=t("admin_badge");
    z.appendChild(b);
  }else{
    const b=document.createElement("button");
    b.type="button";
    b.className="btn btn-mini badge-admin-off";
    b.title=t("modo_administrador_tip");
    b.textContent=t("modo_administrador");
    b.addEventListener("click",elevarSistema);
    z.appendChild(b);
  }
}
async function cargarInfo(){
  SISTEMA.cargandoInfo=true;
  try{ SISTEMA.info=await apiGet("/api/info",10000); }
  catch(e){ SISTEMA.info={admin:null}; } // sin dato de permisos: no se muestra el botón
  finally{ SISTEMA.cargandoInfo=false; pintarAdminTopbar(); renderTabs(); }
}
// ---- Sección 1: Programas al iniciar Windows -------------------------------
async function cargarInicio(){
  SISTEMA.cargandoInicio=true; renderTabs();
  try{
    SISTEMA.inicio=await apiGet("/api/sistema/inicio");
  }catch(err){
    SISTEMA.inicio={ok:false,error:String(err&&err.message?err.message:err)};
  }finally{ SISTEMA.cargandoInicio=false; renderTabs(); }
}
function datosInicioVisibles(){
  const inc=SISTEMA.inicio;
  if(!inc||!inc.ok)return [];
  const f=SISTEMA.filtro;
  const fo=SISTEMA.filtroOrigen||"todos";
  return (inc.entradas||[]).filter(e=>{
    // Filtro rápido por origen (Registro | Carpetas | Tareas).
    if(fo!=="todos"&&String(e.origen||"registro")!==fo)return false;
    return !f||String(e.nombre||"").toLowerCase().includes(f)||String(e.comando||"").toLowerCase().includes(f);
  });
}
function contadorInicio(inc){
  if(!inc||!inc.ok)return "\u2014";
  const vis=datosInicioVisibles();
  const act=vis.filter(e=>e.estado==="activo").length;
  const des=vis.filter(e=>e.estado==="deshabilitado").length;
  let txt=TRP("inicio_contador_act",act,{n:act})+TRP("inicio_contador_des",des,{n:des});
  const total=(inc.entradas||[]).length;
  if(SISTEMA.filtro&&vis.length!==total)txt+=" \u00b7 "+vis.length+TR("of_sep")+total;
  return txt;
}
// Origen de la entrada de inicio: badge de la columna «Origen» y filtro
// rápido. «registro» es el valor por defecto (respalda entradas antiguas).
const INICIO_ORIGENES={
  registro:{k:"registro",t:"entrada_de_las_claves_run_del_registro_hkcu_hklm",cls:"badge-origen-registro"},
  carpeta:{k:"carpeta_2",t:"archivo_o_acceso_directo_en_la_carpeta_de_inicio",cls:"badge-origen-carpeta"},
  tarea:{k:"tarea",t:"tarea_del_programador_de_tareas_con_disparador_a",cls:"badge-origen-tarea"}
};
function badgeOrigenInicio(e){
  const o=String((e&&e.origen)||"registro");
  const info=INICIO_ORIGENES[o]||INICIO_ORIGENES.registro;
  return '<span class="badge '+info.cls+'" title="'+esc(TR(info.t))+'">'+esc(TR(info.k))+"</span>";
}
// Firma Authenticode de la entrada de inicio (v2.2 lote 10): badge claro
// según el estado devuelto por el backend (WinVerifyTrust 100 % offline).
// El editor (si existe) se añade al tooltip, no al texto del badge.
const INICIO_FIRMAS={
  valida:{k:"firma_valida",tip:"firma_valida_tip",cls:"badge-ok"},
  sin_firma:{k:"firma_sin_firma",tip:"firma_sin_firma_tip",cls:"badge-warn"},
  invalida:{k:"firma_invalida",tip:"firma_invalida_tip",cls:"badge-err"},
  no_verificable:{k:"firma_no_verificable",tip:"firma_no_verificable_tip",cls:"badge-muted"}
};
function badgeFirmaInicio(e){
  const info=INICIO_FIRMAS[String((e&&e.firma)||"no_verificable")]||INICIO_FIRMAS.no_verificable;
  let tip=TR(info.tip);
  const editor=e&&e.firma_editor?String(e.firma_editor).trim():"";
  if(editor)tip+=" \u00b7 "+editor;
  return '<span class="badge '+info.cls+'" title="'+esc(tip)+'">'+esc(TR(info.k))+"</span>";
}
function filaInicioHtml(e){
  const activo=e.estado==="activo";
  const ocupado=SISTEMA.ocupadoInicioId===e.id;
  const badgeAmbito=e.ambito==="Sistema"?'<span class="badge badge-info" title="' + esc(TR("ambito_sistema_tip")) + '">' + esc(TR("ambito_sistema")) + '</span>':'<span class="badge badge-muted" title="' + esc(TR("ambito_usuario_tip")) + '">' + esc(TR("ambito_usuario")) + '</span>';
  const badgeEstado=activo?'<span class="badge badge-ok">'+esc(TR("inicio_activo"))+"</span>":'<span class="badge badge-warn">'+esc(TR("inicio_deshabilitado"))+"</span>";
  return "<tr>"+
    '<td class="td-programa" title="'+esc(e.nombre)+'">'+esc(e.nombre)+"</td>"+
    "<td>"+badgeAmbito+"</td>"+
    "<td>"+badgeOrigenInicio(e)+"</td>"+
    '<td class="td-comando" title="'+esc(e.comando)+'">'+esc(e.comando)+"</td>"+
    "<td>"+badgeEstado+"</td>"+
    "<td>"+badgeFirmaInicio(e)+"</td>"+
    '<td class="td-accion"><button class="btn btn-mini" data-inicio-id="'+esc(e.id)+'" data-inicio-nombre="'+esc(e.nombre)+'" data-inicio-ambito="'+esc(e.ambito)+'" data-inicio-origen="'+esc(e.origen||"registro")+'" data-inicio-estado="'+esc(e.estado)+'"'+(ocupado?" disabled":"")+">"+(ocupado?TR("aplicando"):(activo?TR("inicio_deshabilitar"):TR("inicio_habilitar")))+"</button></td>"+
    "</tr>";
}
// Repinta SOLO el <tbody> y el contador (el buscador conserva el foco).
function actualizarTbodyInicio(){
  const tbody=$("inicioTbody"); if(!tbody)return;
  const vis=datosInicioVisibles();
  if(!vis.length){
    tbody.innerHTML='<tr><td colspan="7" class="td-vacio">'+(SISTEMA.filtro||SISTEMA.filtroOrigen!=="todos"?TR("ningun_resultado_para_ese_filtro"):TR("no_hay_entradas_de_inicio_automaticas"))+"</td></tr>";
  }else{
    tbody.innerHTML=vis.map(filaInicioHtml).join("");
  }
  const cont=$("inicioContador"); if(cont)cont.textContent=contadorInicio(SISTEMA.inicio);
}
function renderSistemaInicio(cont){
  const inc=SISTEMA.inicio;
  const fo=SISTEMA.filtroOrigen||"todos";
  const t=document.createElement("section");
  t.className="tarjeta solo-avanzado"; t.id="tarjetaInicio";
  // Filtro rápido por origen: solo repinta el <tbody> y activa el chip,
  // así el buscador conserva el foco mientras se escribe.
  let chips='<div class="sistema-filtros" id="inicioFiltros">';
  for(const [valor,etiqueta] of [["todos",TR("todos")],["registro",TR("registro")],["carpeta",TR("carpetas")],["tarea",TR("filtro_tareas")]]){
    chips+='<button type="button" class="filtro-chip'+(fo===valor?" activo":"")+'" data-origen="'+valor+'">'+etiqueta+"</button>";
  }
  chips+="</div>";
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("inicio_title") + '</h2>'+
    '<span class="sistema-contador" id="inicioContador">'+esc(contadorInicio(inc))+"</span></div>"+
    '<div class="sistema-cab-der">'+chips+
    '<input type="text" id="inicioBuscador" placeholder="' + esc(TR("inicio_buscar_ph")) + '" value="'+esc(SISTEMA.filtro)+'">'+
    '<button class="btn btn-mini" id="inicioActualizar">' + TR("gaming_btn") + '</button></div></div>';
  if(inc&&inc.ok&&inc.admin===false){
    h+='<div class="sistema-aviso">' + TR("inicio_admin_note") + '</div>';
  }
  if(SISTEMA.msgInicio){
    h+='<div class="sistema-estado'+(SISTEMA.msgInicio.charAt(0)==="\u26a0"?" error":"")+'">'+esc(SISTEMA.msgInicio)+"</div>";
  }
  h+='<table class="tabla-sistema"><thead><tr><th>' + TR("programa_th") + '</th><th>' + TR("ambito_th") + '</th><th>' + TR("origen_th") + '</th><th>' + TR("comando_th") + '</th><th>' + TR("estado_th") + '</th><th>' + TR("firma_th") + '</th><th class="th-accion">' + TR("accion_th") + '</th></tr></thead><tbody id="inicioTbody"></tbody></table>';
  t.innerHTML=h;
  cont.appendChild(t);
  const tbody=$("inicioTbody");
  if(SISTEMA.cargandoInicio){
    tbody.innerHTML='<tr><td colspan="7" class="td-vacio">' + TR("inicio_loading") + '</td></tr>';
  }else if(!inc||!inc.ok){
    tbody.innerHTML='<tr><td colspan="7" class="td-vacio">'+esc(!inc?TR("sin_datos_del_gestor_de_inicio"):TR("no_se_pudo_leer_el_inicio_automatico")+(inc.error||TR("error_desconocido")))+"</td></tr>";
  }else{
    actualizarTbodyInicio();
  }
  $("inicioBuscador").addEventListener("input",()=>{ SISTEMA.filtro=$("inicioBuscador").value.trim().toLowerCase(); actualizarTbodyInicio(); });
  $("inicioActualizar").addEventListener("click",()=>{ SISTEMA.msgInicio=null; cargarInicio(); });
  // Chips del filtro por origen: actualizan SOLO el <tbody> y la clase
  // «activo» del chip (sin repintar la tarjeta: el foco del buscador se
  // conserva intacto).
  document.querySelectorAll("#inicioFiltros .filtro-chip").forEach(ch=>{
    ch.addEventListener("click",()=>{
      SISTEMA.filtroOrigen=ch.dataset.origen||"todos";
      document.querySelectorAll("#inicioFiltros .filtro-chip").forEach(c=>c.classList.toggle("activo",c===ch));
      actualizarTbodyInicio();
    });
  });
  // Delegación de eventos: los botones se enlazan por data-id, sin onclick en línea.
  tbody.addEventListener("click",ev=>{
    const btn=ev.target.closest("button[data-inicio-id]");
    if(!btn||btn.disabled)return;
    toggleInicio(btn,btn.dataset.inicioId,btn.dataset.inicioNombre,btn.dataset.inicioAmbito,btn.dataset.inicioEstado,btn.dataset.inicioOrigen);
  });
}
async function toggleInicio(btn,id,nombre,ambito,estado,origen){
  const accion=estado==="activo"?"deshabilitar":"habilitar";
  origen=String(origen||"registro");
  if(accion==="deshabilitar"){
    if(origen==="tarea"){
      // Las tareas del Programador de tareas piden confirmación explícita
      // (aunque su ámbito sea «Usuario»): deshabilitarlas evita que se
      // ejecuten al iniciar sesión. La acción es reversible.
      if(!window.confirm(
        TR("quote_open")+nombre+TR("es_una_tarea_del_programador_de_tareas_con_dispa")+
        TR("la_accion_es_reversible_dstforge_registra_el_cambi")+
        TR("deshabilitar_de_todos_modos")))return;
    }else if(ambito==="Sistema"){
      if(!window.confirm(
        TR("quote_open")+nombre+TR("es_una_entrada_del_ambito_sistema_hklm_afecta_al")+
        TR("dstforge_guarda_un_respaldo_exacto_en_dstforge_start")+
        TR("deshabilitar_de_todos_modos")))return;
    }
  }
  SISTEMA.ocupadoInicioId=id;
  btn.disabled=true;
  btn.textContent=accion==="deshabilitar"?TR("deshabilitando"):TR("habilitando");
  try{
    const r=await api("/api/sistema/inicio/toggle",{accion,id,nombre,ambito,origen});
    SISTEMA.msgInicio=(r.ok?"\u2713 ":TR("k"))+(r.mensaje||r.error||"");
    SISTEMA.ocupadoInicioId=null;
    await cargarInicio(); // recarga la lista con el estado real del sistema
  }catch(err){
    SISTEMA.msgInicio=TR("error")+(err&&err.message?err.message:String(err));
    SISTEMA.ocupadoInicioId=null;
    renderTabs();
  }
}
// ---- Sección 1b: Programador de tareas (v2.4) --------------------------------
// Misma estructura visual que «Programas al iniciar Windows»: buscador por
// nombre/autor, filtro Solo activas / Todas, checkbox «Mostrar tareas de
// Windows (solo lectura)» y respaldo reversible en dstforge_tareas_backup.json.
// Las tareas \Microsoft\Windows\ salen con badge «Sistema» y botón de solo
// lectura (el backend además las bloquea con 403 ante cualquier toggle).
async function cargarTareas(incluirSistema){
  SISTEMA.cargandoTareas=true; renderTabs();
  try{
    SISTEMA.tareas=await apiGet("/api/sistema/tareas"+(incluirSistema?"?incluir_sistema=1":""),25000);
  }catch(err){
    SISTEMA.tareas={ok:false,error:String(err&&err.message?err.message:err)};
  }finally{ SISTEMA.cargandoTareas=false; renderTabs(); }
}
function datosTareasVisibles(){
  const tc=SISTEMA.tareas;
  if(!tc||!tc.ok)return [];
  const f=SISTEMA.filtroTareas;
  return (tc.tareas||[]).filter(x=>{
    if(SISTEMA.soloActivasTareas&&!x.habilitada)return false;
    if(!f)return true;
    return String(x.nombre||"").toLowerCase().includes(f)||String(x.autor||"").toLowerCase().includes(f);
  });
}
function contadorTareas(){
  const tc=SISTEMA.tareas;
  if(!tc||!tc.ok)return "\u2014";
  const vis=datosTareasVisibles();
  let txt=vis.length+" "+TRP("tareas_contador",vis.length,{n:vis.length});
  const total=(tc.tareas||[]).length;
  if(vis.length!==total)txt+=" \u00b7 "+vis.length+TR("of_sep")+total;
  return txt;
}
function badgeEstadoTarea(x){
  const st=String(x.estado||"");
  if(st==="Ready")return '<span class="badge badge-ok">'+esc(TR("tareas_estado_ready"))+"</span>";
  if(st==="Running")return '<span class="badge badge-info">'+esc(TR("tareas_estado_running"))+"</span>";
  if(st.toLowerCase()==="disabled")return '<span class="badge badge-warn">'+esc(TR("tareas_estado_disabled"))+"</span>";
  return '<span class="badge badge-muted">'+esc(st||"\u2014")+"</span>";
}
function filaTareaHtml(x){
  const ocupado=SISTEMA.ocupadoTareaId===x.id_completo;
  const badgeSis=x.es_sistema?' <span class="badge badge-info" title="'+esc(TR("tareas_sistema_tip"))+'">'+esc(TR("ambito_sistema"))+"</span>":"";
  const badgeAdm=(!x.es_sistema&&x.requiere_admin)?' <span class="badge badge-warn" title="'+esc(TR("tareas_admin_tip"))+'">'+esc(TR("modo_administrador"))+"</span>":"";
  const res=Number(x.ultimo_resultado||0);
  let tipRes=TR("tareas_resultado_th");
  if(res===267009)tipRes=TR("tareas_resultado_ejec_tip");
  else if(res===267011)tipRes=TR("tareas_resultado_pendiente_tip");
  const badgeRes=res===0
    ?'<span class="badge badge-ok" title="'+esc(TR("tareas_resultado_ok_tip"))+'">0</span>'
    :'<span class="badge badge-warn" title="'+esc(tipRes)+'">'+res+"</span>";
  const hab=x.habilitada!==false;
  // Tareas de \Microsoft\Windows\: botón deshabilitado «Solo lectura».
  const btn=x.es_sistema
    ?'<button class="btn btn-mini" disabled>'+esc(TR("tareas_solo_lectura"))+"</button>"
    :'<button class="btn btn-mini" data-tarea-id="'+esc(x.id_completo)+'" data-tarea-ruta="'+esc(x.ruta)+'" data-tarea-nombre="'+esc(x.nombre)+'" data-tarea-hab="'+(hab?"1":"0")+'"'+(ocupado?" disabled":"")+">"+(ocupado?TR("aplicando"):(hab?TR("tareas_deshabilitar"):TR("tareas_habilitar")))+"</button>";
  return "<tr>"+
    '<td class="td-programa">'+esc(x.nombre)+badgeSis+badgeAdm+"</td>"+
    '<td class="td-comando" title="'+esc(x.ruta)+'">'+esc(x.ruta)+"</td>"+
    "<td>"+badgeEstadoTarea(x)+"</td>"+
    "<td>"+esc(x.autor||"\u2014")+"</td>"+
    "<td>"+esc(x.ultima_ejecucion||"\u2014")+"</td>"+
    "<td>"+badgeRes+"</td>"+
    '<td class="td-accion">'+btn+"</td>"+
    "</tr>";
}
// Repinta SOLO el <tbody> y el contador (el buscador conserva el foco).
function actualizarTbodyTareas(){
  const tbody=$("tareasTbody"); if(!tbody)return;
  const vis=datosTareasVisibles();
  if(!vis.length){
    tbody.innerHTML='<tr><td colspan="7" class="td-vacio">'+(SISTEMA.filtroTareas||SISTEMA.soloActivasTareas?TR("tareas_empty"):TR("tareas_no_data"))+"</td></tr>";
  }else{
    tbody.innerHTML=vis.map(filaTareaHtml).join("");
  }
  const cont=$("tareasContador"); if(cont)cont.textContent=contadorTareas();
}
function renderSistemaTareas(cont){
  const tc=SISTEMA.tareas;
  const so=SISTEMA.soloActivasTareas;
  const t=document.createElement("section");
  t.className="tarjeta solo-avanzado"; t.id="tarjetaTareas";
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("tareas_title") + '</h2>'+
    '<span class="sistema-contador" id="tareasContador">'+esc(contadorTareas())+"</span></div>"+
    '<div class="sistema-cab-der">'+
    '<div class="sistema-filtros" id="tareasFiltros">'+
    '<button type="button" class="filtro-chip'+(so?" activo":"")+'" data-activas="1">'+esc(TR("tareas_solo_activas"))+"</button>"+
    '<button type="button" class="filtro-chip'+(so?"":" activo")+'" data-activas="0">'+esc(TR("tareas_todas"))+"</button>"+
    "</div>"+
    '<label class="tareas-mostrar-windows"><input type="checkbox" id="tareasMostrarWindows"'+(SISTEMA.mostrarWindowsTareas?" checked":"")+"> "+esc(TR("tareas_mostrar_windows"))+"</label>"+
    '<input type="text" id="tareasBuscador" placeholder="' + esc(TR("tareas_buscar_ph")) + '" value="'+esc(SISTEMA.filtroTareas)+'">'+
    '<button class="btn btn-mini" id="tareasActualizar">' + TR("tareas_actualizar") + "</button></div></div>";
  if(tc&&tc.ok&&tc.admin===false){
    h+='<div class="sistema-aviso">' + TR("tareas_admin_note") + '</div>';
  }
  if(SISTEMA.msgTareas){
    h+='<div class="sistema-estado'+(SISTEMA.msgTareas.charAt(0)==="\u26a0"?" error":"")+'">'+esc(SISTEMA.msgTareas)+"</div>";
  }
  h+='<table class="tabla-sistema"><thead><tr><th>' + TR("tareas_nombre_th") + '</th><th>' + TR("tareas_ruta_th") + '</th><th>' + TR("estado_th") + '</th><th>' + TR("tareas_autor_th") + '</th><th>' + TR("tareas_ultima_ejec_th") + '</th><th>' + TR("tareas_resultado_th") + '</th><th class="th-accion">' + TR("accion_th") + '</th></tr></thead><tbody id="tareasTbody"></tbody></table>';
  t.innerHTML=h;
  cont.appendChild(t);
  const tbody=$("tareasTbody");
  if(SISTEMA.cargandoTareas){
    tbody.innerHTML='<tr><td colspan="7" class="td-vacio">' + TR("tareas_loading") + '</td></tr>';
  }else if(!tc||!tc.ok){
    tbody.innerHTML='<tr><td colspan="7" class="td-vacio">'+esc(TR("tareas_err"))+(tc&&tc.error?esc(tc.error):"")+"</td></tr>";
  }else{
    actualizarTbodyTareas();
  }
  $("tareasBuscador").addEventListener("input",()=>{ SISTEMA.filtroTareas=$("tareasBuscador").value.trim().toLowerCase(); actualizarTbodyTareas(); });
  $("tareasActualizar").addEventListener("click",()=>{ SISTEMA.msgTareas=null; cargarTareas(SISTEMA.mostrarWindowsTareas); });
  $("tareasMostrarWindows").addEventListener("change",ev=>{ SISTEMA.mostrarWindowsTareas=ev.target.checked; SISTEMA.msgTareas=null; cargarTareas(SISTEMA.mostrarWindowsTareas); });
  // Chips Solo activas / Todas: actualizan SOLO el <tbody> y la clase
  // «activo» del chip (el foco del buscador se conserva intacto).
  document.querySelectorAll("#tareasFiltros .filtro-chip").forEach(ch=>{
    ch.addEventListener("click",()=>{
      SISTEMA.soloActivasTareas=ch.dataset.activas==="1";
      document.querySelectorAll("#tareasFiltros .filtro-chip").forEach(c=>c.classList.toggle("activo",c===ch));
      actualizarTbodyTareas();
    });
  });
  // Delegación de eventos: los botones se enlazan por data-id, sin onclick en línea.
  tbody.addEventListener("click",ev=>{
    const btn=ev.target.closest("button[data-tarea-id]");
    if(!btn||btn.disabled)return;
    toggleTarea(btn,btn.dataset.tareaId,btn.dataset.tareaRuta,btn.dataset.tareaNombre,btn.dataset.tareaHab);
  });
}
async function toggleTarea(btn,idCompleto,ruta,nombre,habilitada){
  const habilitar=habilitada!=="1";
  if(!habilitar){
    // Confirmación explícita antes de deshabilitar: el respaldo previo se
    // guarda en dstforge_tareas_backup.json (cambio 100% reversible).
    if(!window.confirm(TR("tareas_confirm_des",{n:nombre,r:ruta,f:"dstforge_tareas_backup.json"})))return;
  }
  SISTEMA.ocupadoTareaId=idCompleto;
  btn.disabled=true;
  btn.textContent=TR("aplicando");
  try{
    const r=await api("/api/sistema/tareas/toggle",{ruta,nombre,habilitar});
    SISTEMA.msgTareas=(r.ok?"\u2713 ":TR("k"))+(r.mensaje||r.error||"");
    SISTEMA.ocupadoTareaId=null;
    await cargarTareas(SISTEMA.mostrarWindowsTareas); // recarga con el estado real
  }catch(err){
    // 403 requiere_admin → aviso claro de elevación (mensajeError403);
    // 403 tarea_sistema / otros → mensaje del backend tal cual.
    SISTEMA.msgTareas=err&&err.status===403&&err.datos?mensajeError403(err):TR("k")+(err&&err.message?err.message:String(err));
    SISTEMA.ocupadoTareaId=null;
    renderTabs();
  }
}
// ---- Sección 2: Salud de discos físicos --------------------------------------
async function cargarDiscos(){
  SISTEMA.cargandoDiscos=true; renderTabs();
  try{
    SISTEMA.discos=await apiGet("/api/sistema/discos");
    if(SISTEMA.discos&&SISTEMA.discos.ok&&Array.isArray(SISTEMA.discos.discos)){
      SMART_RESUMEN=SISTEMA.discos.discos;
    }
  }catch(err){
    SISTEMA.discos={ok:false,error:String(err&&err.message?err.message:err)};
  }finally{ SISTEMA.cargandoDiscos=false; renderTabs(); }
}
function discoCardHtml(d){
  const saludRaw=String(d.salud==null?"":d.salud).trim();
  const saludLow=saludRaw.toLowerCase();
  let cls="badge-muted",etiq=saludRaw||TR("estado_desconocido");
  if(saludLow==="healthy"){cls="badge-ok";etiq=TR("salud_healthy");}
  else if(saludLow==="warning"){cls="badge-warn";etiq=TR("salud_warning");}
  else if(saludLow==="unhealthy"){cls="badge-err";etiq=TR("salud_unhealthy");}
  const cap=d.bytes!=null?fmtBytes(d.bytes):(d.gb!=null?Number(d.gb).toFixed(1)+" GB":"\u2014");
  const tipo=String(d.tipo==null?"":d.tipo).trim();
  const bus=String(d.bus==null?"":d.bus).trim();
  const letrasArr=Array.isArray(d.letras)?d.letras.filter(Boolean):[];
  const meta=[tipo,bus&&bus.toLowerCase()!==tipo.toLowerCase()?bus:"",cap,letrasArr.length?TR("drv_unidades_pref")+letrasArr.join(", "):""].filter(Boolean).join(" \u00b7 ");
  const hayErrL=_numValido(d.errores_lectura),hayErrE=_numValido(d.errores_escritura);
  // Ambos contadores null -> «—»; con al menos uno válido (incluido 0) se
  // muestran ambos lados, usando «—» en el que falte (p. ej. «0 / —»).
  const errores=(!hayErrL&&!hayErrE)?"\u2014":fmtEntero(d.errores_lectura)+" / "+fmtEntero(d.errores_escritura);
  // Métricas exclusivas del lector NVMe nativo: las filas solo se pintan
  // cuando el dato existe (sin sufijos sueltos ni «—» de relleno).
  const filas=[[TR("smart_temperatura"),fmtSmartVal(d.temperatura_c," \u00b0C")],
               [TR("smart_desgaste"),fmtSmartVal(d.desgaste_pct," %")]];
  if(_numValido(d.vida_util_pct))filas.push([TR("vida_util"),fmtSmartVal(d.vida_util_pct," %")]);
  if(_numValido(d.repuesto_disponible_pct))filas.push([TR("smart_reserva"),fmtSmartVal(d.repuesto_disponible_pct," %")]);
  filas.push([TR("smart_horas"),fmtHoras(d.horas_encendido)]);
  if(_numValido(d.tbw_tb))filas.push([TR("datos_escritos"),fmtTb(d.tbw_tb)]);
  if(_numValido(d.tbr_tb))filas.push([TR("smart_lecturas"),fmtTb(d.tbr_tb)]);
  if(_numValido(d.ciclos_encendido))filas.push([TR("smart_ciclos"),fmtEntero(d.ciclos_encendido)]);
  filas.push([TR("smart_errores_rw"),errores]);
  if(_numValido(d.errores_medios))filas.push([TR("smart_errores_medios"),fmtEntero(d.errores_medios)]);
  if(_numValido(d.tiempo_temp_aviso_min)&&Number(d.tiempo_temp_aviso_min)>0){
    filas.push([TR("smart_temp_aviso"),fmtEntero(d.tiempo_temp_aviso_min)+" min"]);
  }
  if(_numValido(d.tiempo_temp_critica_min)&&Number(d.tiempo_temp_critica_min)>0){
    filas.push([TR("tiempo_temp_critica"),fmtEntero(d.tiempo_temp_critica_min)+" min"]);
  }
  const critWarn=_numValido(d.critical_warning)&&Number(d.critical_warning)>0;
  const alertaHtml=critWarn?'<div class="disco-alerta-crit">' + TR("discos_crit_alert")+Number(d.critical_warning).toString(16).toUpperCase().padStart(2,"0")+TR("discos_crit_tail"):"";
  // Etiqueta tenue con el origen de las métricas (NVMe IOCTL / Mixto /
  // Windows CIM) cuando el backend lo informa.
  const fuente=String(d.fuente_smart==null?"":d.fuente_smart).trim();
  return '<div class="disco-card">'+
    '<div class="disco-card-modelo" title="'+esc(d.modelo)+'">'+esc(d.modelo)+"</div>"+
    '<div class="disco-card-meta">'+esc(meta)+"</div>"+
    '<div class="disco-card-salud"><span class="badge '+cls+'">'+esc(etiq)+"</span>"+
      (fuente?'<span class="disco-fuente" title="' + esc(TR("discos_smart_src_tip")) + '">'+esc(fuente)+"</span>":"")+
      (d.operativo?'<span class="disco-card-ops">' + TR("discos_operativo")+esc(d.operativo)+"</span>":"")+
    "</div>"+
    alertaHtml+
    '<div class="disco-smart">'+filas.map(f=>'<div class="disco-smart-fila"><span class="disco-smart-lbl">'+esc(f[0])+'</span><span class="disco-smart-val">'+esc(f[1])+"</span></div>").join("")+"</div>"+
    "</div>";
}
// ¿Trae algún sensor SMART con dato real? (0 cuenta como dato disponible.)
function discoTraeSmart(d){
  return _numValido(d.temperatura_c)||_numValido(d.desgaste_pct)||_numValido(d.vida_util_pct)||_numValido(d.horas_encendido)||_numValido(d.errores_lectura)||_numValido(d.errores_escritura)||_numValido(d.repuesto_disponible_pct)||_numValido(d.tbw_tb)||_numValido(d.tbr_tb)||_numValido(d.ciclos_encendido)||_numValido(d.errores_medios)||_numValido(d.critical_warning);
}
// Nota tenue de la tarjeta de discos: SOLO cuando el backend indica
// admin===false y ningún disco trajo métricas SMART (lectura de sensores que
// exige elevación). Con privilegios de administrador no se muestra nada.
function notaSmartAdminHtml(d){
  const discs=(d&&d.ok&&d.discos)||[];
  if(!d||!d.ok||d.admin!==false||!discs.length||discs.some(discoTraeSmart))return "";
  return '<div class="disco-nota">' + TR("discos_smart_nodata") + '</div>';
}
function renderSistemaDiscos(cont){
  const d=SISTEMA.discos;
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="tarjetaDiscos";
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("discos_title") + '</h2></div>'+
    '<div class="sistema-cab-der"><button class="btn btn-mini" id="discosActualizar">' + TR("gaming_btn") + '</button></div></div>';
  if(SISTEMA.msgDiscos){
    h+='<div class="sistema-estado error">'+esc(SISTEMA.msgDiscos)+"</div>";
  }
  h+=notaSmartAdminHtml(d);
  h+='<div class="discos-grid" id="discosGrid"></div>';
  t.innerHTML=h;
  cont.appendChild(t);
  const grid=$("discosGrid");
  if(SISTEMA.cargandoDiscos){
    grid.innerHTML='<div class="disco-card disco-card-vacio">' + TR("discos_loading") + '</div>';
  }else if(!d){
    grid.innerHTML='<div class="disco-card disco-card-vacio">' + TR("discos_no_data") + '</div>';
  }else if(!d.ok){
    grid.innerHTML='<div class="disco-card disco-card-vacio">' + TR("discos_err")+esc(d.error||TR("error_desconocido"))+"</div>";
  }else if(!(d.discos||[]).length){
    grid.innerHTML='<div class="disco-card disco-card-vacio">' + TR("discos_none") + '</div>';
  }else{
    grid.innerHTML=d.discos.map(discoCardHtml).join("");
  }
  $("discosActualizar").addEventListener("click",()=>{ SISTEMA.msgDiscos=null; cargarDiscos(); });
}
// ---- Sección 3: Mantenimiento y reparación (SFC / DISM) ----------------------
function renderMantCard(){
  const t=document.createElement("section");
  t.className="tarjeta solo-avanzado"; t.id="mantTarjeta";
  const est=SISTEMA.mant;
  const activo=!!(est&&est.activo);
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("mant_title") + '</h2></div></div>';
  if(SISTEMA.inicio&&SISTEMA.inicio.ok&&SISTEMA.inicio.admin===false){
    h+='<div class="sistema-aviso">' + TR("winsxs_admin_note") + '</div>';
  }
  if(SISTEMA.msgMant){
    h+='<div class="sistema-estado'+(SISTEMA.msgMant.charAt(0)==="\u26a0"?" error":"")+'">'+esc(SISTEMA.msgMant)+"</div>";
  }
  h+='<div class="mant-grid">';
  for(const tarea of MANT_TAREAS){
    h+='<div class="mant-card">'+
       '<div class="mant-card-titulo">'+esc(catTxt(tarea,"titulo"))+"</div>"+
       '<div class="mant-card-cmd">'+esc(tarea.cmd)+"</div>"+
       '<div class="mant-card-desc">'+esc(catTxt(tarea,"desc"))+"</div>"+
       '<button class="btn btn-mini mant-card-btn" data-mant-accion="'+esc(tarea.accion)+'"'+(activo?" disabled":"")+">" + TR("run_btn") + "</button>"+
       "</div>";
  }
  h+="</div>";
  if(activo){
    h+='<div class="mant-activo"><span class="mant-pulso"></span><span>' + TR("running_prefix")+esc(mantLabel(est))+'</span><span class="mant-tiempo">'+fmtMmSs(est.transcurrida_s)+"</span></div>";
  }else if(est&&(est.salida||est.error||est.codigo!=null)){
    h+='<div class="mant-resultado"><span class="badge '+(est.ok?"badge-ok":"badge-err")+'">'+(est.ok?TR("completado"):TR("error_2"))+"</span> " + TR("task_label")+esc(mantLabel(est))+TR("task_done_code")+(est.codigo==null?"\u2014":esc(String(est.codigo)))+TR("punto_duracion")+fmtMmSs(est.duracion_s)+"</div>";
  }else if(!est){
    h+='<div class="subtitulo" style="margin:10px 0 0">' + TR("mant_no_data") + '</div>';
  }
  if(est&&est.salida){
    h+='<pre class="salida-sistema" id="mantSalida">'+esc(est.salida)+"</pre>"+
       '<div class="mant-salida-pie"><button class="btn btn-mini" id="mantCopiar">' + TR("copy_out_btn") + '</button></div>';
  }else if(est&&!activo&&est.error){
    h+='<pre class="salida-sistema">'+esc(est.error)+"</pre>";
  }
  t.innerHTML=h;
  t.querySelectorAll("button[data-mant-accion]").forEach(b=>b.addEventListener("click",()=>iniciarMantenimiento(b.dataset.mantAccion,b)));
  // Búsquedas con querySelector sobre la propia tarjeta: en el momento de
  // construir el nodo todavía NO está adjunto al documento, por lo que
  // document.getElementById ("$") devolvería null.
  const bc=t.querySelector("#mantCopiar");
  if(bc)bc.addEventListener("click",async()=>{
    const pre=t.querySelector("#mantSalida"); if(!pre)return;
    try{
      await api("/api/copy_clipboard",{texto:pre.textContent});
      bc.textContent=TR("copiado"); bc.classList.add("copiado");
      setTimeout(()=>{bc.textContent=TR("copiar_salida");bc.classList.remove("copiado");},1200);
    }catch(e){ /* sin portapapeles: el usuario puede copiar a mano del <pre> */ }
  });
  return t;
}
// Reemplaza SOLO la tarjeta de mantenimiento (el polling no repinta Inicio ni
// Discos, y solo actúa mientras la pestaña activa sea la correspondiente).
function reemplazarTarjetaMant(){
  if(TAB==="sistema"){
    const viejo=$("mantTarjeta"); if(viejo)viejo.replaceWith(renderMantCard());
  }
  if(TAB==="limpieza"){
    const viejo=$("winsxsTarjeta"); if(viejo)viejo.replaceWith(renderWinsxsCard());
  }
}
async function consultarMantEstado(){
  try{
    const r=await apiGet("/api/sistema/mantenimiento/estado");
    SISTEMA.mant=r.estado;
    if(SISTEMA.mant&&SISTEMA.mant.activo)iniciarPollMant();
  }catch(err){ /* sin conexión: se conserva el último estado conocido */ }
  reemplazarTarjetaMant();
}
function iniciarPollMant(){
  detenerPollMant(); // nunca deja dos temporizadores superpuestos
  SISTEMA.pollTimer=setInterval(tickMant,2500);
}
function detenerPollMant(){
  if(SISTEMA.pollTimer){ clearInterval(SISTEMA.pollTimer); SISTEMA.pollTimer=null; }
}
async function tickMant(){
  try{
    const r=await apiGet("/api/sistema/mantenimiento/estado");
    SISTEMA.mant=r.estado;
    if(!SISTEMA.mant||!SISTEMA.mant.activo)detenerPollMant(); // tarea terminada
  }catch(err){
    detenerPollMant(); // error de red: se detiene el sondeo
  }
  reemplazarTarjetaMant();
}
async function iniciarMantenimiento(accion,btn){
  if(SISTEMA.pollTimer||(SISTEMA.mant&&SISTEMA.mant.activo))return;
  const tarea=MANT_TAREAS.find(x=>x.accion===accion);
  if(!tarea)return;
  if(tarea.lento&&!window.confirm(
    TR("quote_open")+catTxt(tarea,"titulo")+TR("close_paren_pfx")+tarea.cmd+TR("mant_confirm_tail")+
    TR("no_cierres_dstforge")))return;
  btn.disabled=true; btn.textContent=TR("lanzando");
  try{
    await api("/api/sistema/mantenimiento/iniciar",{accion});
    SISTEMA.msgMant=null;
    // Estado optimista: los 4 botones quedan deshabilitados y aparece el
    // indicador activo hasta que el primer tick del polling confirme.
    SISTEMA.mant={activo:true,accion:accion,etiqueta:tarea.titulo,transcurrida_s:0,salida:"",error:null,codigo:null,ok:null};
    reemplazarTarjetaMant();
    iniciarPollMant();
  }catch(err){
    const msg=String(err&&err.message?err.message:err);
    if(err.status===403)SISTEMA.msgMant=mensajeError403(err);
    else if(err.status===409)SISTEMA.msgMant=TR("k")+msg; // ya hay otra tarea en curso
    else SISTEMA.msgMant=TR("mant_error_iniciar")+msg;
    btn.disabled=false; btn.textContent=TR("ejecutar");
    reemplazarTarjetaMant();
  }
}

// ---- Sección 4: Evaluación de rendimiento de Windows (WinSAT) ---------------
// Lee las puntuaciones guardadas por la última «winsat formal» (CIM
// Win32_WinSAT) y permite lanzar una nueva en segundo plano con polling de
// 3 s mientras corre. Tarjeta visible en Modo Normal y Avanzado (sin
// «solo-avanzado»): es solo lectura salvo el botón de ejecución.
const WIN_SAT_MAX=9.9;
const WIN_SAT_COMPONENTES=[
  ["cpu","winsat_cpu"],
  ["ram","memoria_ram"],
  ["disco","disco_principal"],
  ["graficos","graficos_escritorio"],
  ["juegos_3d","graficos_3d_juegos"],
];
// Color dinámico del medidor y de las barras: rojo <5.0, ámbar 5.0–7.4,
// verde >=7.5 (sin dato: gris discreto).
function winSatColor(v){
  if(!_numValido(v))return "#8b93a1";
  if(Number(v)<5.0)return "#ff453a";
  if(Number(v)<7.5)return "#ff9f0a";
  return "#30d158";
}
// Medidor circular abierto (velocímetro): arco de 270° en SVG puro. El grupo
// rota 135° para que la apertura quede abajo; el dash de 0.75·C dibuja el
// arco y el progreso recorta proporcionalmente promedio/9.9.
function winSatMedidorHtml(promedio){
  const r=48,C=(2*Math.PI*r),arco=0.75*C;
  const num=_numValido(promedio);
  const frac=num?Math.max(0,Math.min(1,Number(promedio)/WIN_SAT_MAX)):0;
  const color=winSatColor(promedio);
  const txt=num?Number(promedio).toFixed(1):"\u2014";
  let h='<svg class="winsat-medidor" viewBox="0 0 120 120" role="img" aria-label="' + esc(TR("winsat_aria")) + '">';
  h+='<g transform="rotate(135 60 60)">';
  h+='<circle cx="60" cy="60" r="'+r+'" fill="none" stroke="rgba(255,255,255,.09)" stroke-width="9" stroke-linecap="round" stroke-dasharray="'+arco.toFixed(2)+' '+C.toFixed(2)+'"/>';
  if(frac>0){
    h+='<circle class="winsat-progreso" cx="60" cy="60" r="'+r+'" fill="none" stroke="'+color+'" stroke-width="9" stroke-linecap="round" stroke-dasharray="'+(arco*frac).toFixed(2)+' '+C.toFixed(2)+'"/>';
  }
  h+='</g>';
  h+='<text class="winsat-valor" x="60" y="60" text-anchor="middle">'+txt+"</text>";
  h+='<text class="winsat-max" x="60" y="76" text-anchor="middle">/ '+WIN_SAT_MAX.toFixed(1)+"</text>";
  return h+"</svg>";
}
function winSatFilaHtml(clave,nombre){
  const p=(SISTEMA.winsat&&SISTEMA.winsat.puntuacion)||null;
  const v=p?p[clave]:null;
  const num=_numValido(v);
  const frac=num?Math.max(0,Math.min(1,Number(v)/WIN_SAT_MAX)):0;
  const color=winSatColor(v);
  const texto=num?Number(v).toFixed(1)+" / "+WIN_SAT_MAX.toFixed(1):"\u2014 / 9.9";
  return '<div class="winsat-fila">'+
    '<div class="winsat-fila-nombre">'+esc(nombre)+"</div>"+
    '<div class="winsat-fila-barra"><div class="winsat-fila-progreso" style="width:'+(frac*100).toFixed(1)+"%;background:"+color+'"></div></div>'+
    '<div class="winsat-fila-num">'+texto+"</div>"+
    "</div>";
}
function renderWinSATCard(){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="tarjetaWinSAT";
  const r=SISTEMA.winsat;
  const p=(r&&r.puntuacion)||null;
  const tarea=SISTEMA.winsatTarea;
  const activo=!!(tarea&&tarea.activo);
  const previo=tarea&&!activo&&tarea.ok!=null;
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("winsat_title") + '</h2></div>'+
    '<div class="sistema-cab-der">'+
    '<button class="btn btn-mini" id="winSatActualizar"'+(SISTEMA.cargandoWinsat?" disabled":"")+">" + TR("gaming_btn") + "</button>"+
    '<button class="btn btn-mini" id="winSatEjecutar"'+(activo?" disabled":"")+">"+(activo?TR("evaluando"):TR("winsat_eval_now"))+"</button></div></div>";
  h+='<div class="subtitulo" style="margin-bottom:6px">' + TR("winsat_desc") + '</div>';
  if(r&&r.ok&&r.admin===false){
    h+='<div class="sistema-aviso">' + TR("winsat_admin") + '</div>';
  }
  if(SISTEMA.msgWinsat){
    h+='<div class="sistema-estado'+(SISTEMA.msgWinsat.charAt(0)==="\u26a0"?" error":"")+'">'+esc(SISTEMA.msgWinsat)+"</div>";
  }
  h+='<div class="winsat-cuerpo">'+winSatMedidorHtml(p?p.promedio:null)+
     '<div class="winsat-spr">' + TR("winsat_spr")+(p&&_numValido(p.general)?Number(p.general).toFixed(1):"\u2014")+"</div></div>";
  if(SISTEMA.cargandoWinsat){
    h+='<div class="winsat-nota">' + TR("winsat_saving") + '</div>';
  }else if(!r||!r.ok){
    h+='<div class="winsat-nota">'+esc(!r?TR("winsat_no_data"):TR("winsat_err")+(r.error||TR("error_desconocido")))+"</div>";
  }else if(!r.disponible){
    h+='<div class="winsat-nota">' + TR("winsat_no_eval") + '</div>';
  }
  if(activo){
    h+='<div class="mant-activo"><span class="mant-pulso"></span><span>' + TR("winsat_running") + '</span><span class="mant-tiempo">'+fmtMmSs(tarea.transcurrida_s)+"</span></div>";
  }else if(previo){
    h+='<div class="mant-resultado"><span class="badge '+(tarea.ok?"badge-ok":"badge-err")+'">'+(tarea.ok?TR("completado"):TR("error_2"))+"</span> " + TR("winsat_done")+fmtMmSs(tarea.duracion_s)+(tarea.error?" \u00b7 "+esc(tarea.error):"")+"</div>";
  }
  const abierto=!!SISTEMA.winsatDetalles;
  h+='<div class="winsat-detalles-cab"><button class="btn btn-mini winsat-toggle" id="winSatToggle">'+(abierto?TR("winsat_hide_details"):TR("winsat_show_details"))+"</button></div>";
  h+='<div class="winsat-detalles'+(abierto?"":" oculto")+'" id="winSatDetalles">'+
     WIN_SAT_COMPONENTES.map(c=>winSatFilaHtml(c[0],TR(c[1]))).join("")+"</div>";
  t.innerHTML=h;
  t.querySelector("#winSatActualizar").addEventListener("click",()=>{ SISTEMA.msgWinsat=null; cargarWinSAT(); });
  t.querySelector("#winSatEjecutar").addEventListener("click",ejecutarWinSAT);
  t.querySelector("#winSatToggle").addEventListener("click",()=>{ SISTEMA.winsatDetalles=!SISTEMA.winsatDetalles; reemplazarTarjetaWinSAT(); });
  return t;
}
// Reemplaza SOLO la tarjeta WinSAT (el polling no repinta el resto de la
// pestaña; solo actúa mientras la activa sea «Sistema»).
function reemplazarTarjetaWinSAT(){
  if(TAB==="sistema"){
    const viejo=$("tarjetaWinSAT"); if(viejo)viejo.replaceWith(renderWinSATCard());
  }
}
async function cargarWinSAT(){
  SISTEMA.cargandoWinsat=true; renderTabs();
  try{
    const r=await apiGet("/api/sistema/winsat");
    SISTEMA.winsat=r;
    SISTEMA.winsatTarea=r.tarea||SISTEMA.winsatTarea;
    if(SISTEMA.winsatTarea&&SISTEMA.winsatTarea.activo)iniciarPollWinSAT();
  }catch(err){
    SISTEMA.winsat={ok:false,error:String(err&&err.message?err.message:err)};
  }finally{ SISTEMA.cargandoWinsat=false; renderTabs(); }
}
// Consulta ligera del estado (no repone SISTEMA.winsat si la petición falla).
async function consultarWinSATEstado(){
  try{
    const r=await apiGet("/api/sistema/winsat");
    SISTEMA.winsat=r;
    SISTEMA.winsatTarea=r.tarea||SISTEMA.winsatTarea;
    if(SISTEMA.winsatTarea&&SISTEMA.winsatTarea.activo)iniciarPollWinSAT();
  }catch(err){ /* sin conexión: se conserva el último estado conocido */ }
  reemplazarTarjetaWinSAT();
}
function iniciarPollWinSAT(){
  detenerPollWinSAT(); // nunca deja dos temporizadores superpuestos
  SISTEMA.winsatPollTimer=setInterval(tickWinSAT,3000);
}
function detenerPollWinSAT(){
  if(SISTEMA.winsatPollTimer){ clearInterval(SISTEMA.winsatPollTimer); SISTEMA.winsatPollTimer=null; }
}
async function tickWinSAT(){
  try{
    const r=await apiGet("/api/sistema/winsat");
    SISTEMA.winsat=r;
    SISTEMA.winsatTarea=r.tarea||SISTEMA.winsatTarea;
    if(!SISTEMA.winsatTarea||!SISTEMA.winsatTarea.activo){
      detenerPollWinSAT(); // evaluación terminada: puntuaciones ya recargadas
    }
  }catch(err){
    detenerPollWinSAT(); // error de red: se detiene el sondeo
  }
  reemplazarTarjetaWinSAT();
}
async function ejecutarWinSAT(){
  if(SISTEMA.winsatPollTimer||(SISTEMA.winsatTarea&&SISTEMA.winsatTarea.activo))return;
  if(!window.confirm(
    TR("winsat_confirm_l1")+
    TR("winsat_confirm_l2")+
    TR("winsat_confirm_l3")+
    TR("winsat_confirm_l4")+
    TR("winsat_confirm_l5")+
    TR("continuar")))return;
  try{
    await api("/api/sistema/winsat/ejecutar",{});
    SISTEMA.msgWinsat=null;
    // Estado optimista: el botón queda deshabilitado y aparece el indicador
    // activo hasta que el primer tick del polling confirme.
    SISTEMA.winsatTarea={activo:true,transcurrida_s:0,ok:null,error:null};
    reemplazarTarjetaWinSAT();
    iniciarPollWinSAT();
  }catch(err){
    const msg=String(err&&err.message?err.message:err);
    if(err.status===403)SISTEMA.msgWinsat=mensajeError403(err);
    else if(err.status===409)SISTEMA.msgWinsat=TR("k")+msg; // ya hay evaluación en curso
    else SISTEMA.msgWinsat=TR("winsat_error_iniciar")+msg;
    reemplazarTarjetaWinSAT();
  }
}

// ---- Limpieza profunda: componentes obsoletos de Windows (WinSxS) -----------
// Reutiliza el mecanismo de mantenimiento asíncrono de la pestaña «Sistema»
// (hilo + _iniciar_operacion() en el backend + polling + salida en <pre>):
// acción «winsxs» de /api/sistema/mantenimiento/iniciar.
function renderWinsxsCard(){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="winsxsTarjeta";
  const est=SISTEMA.mant;
  const activo=!!(est&&est.activo&&est.accion==="winsxs");
  const otraActiva=!!(est&&est.activo&&est.accion!=="winsxs");
  const previo=est&&!activo&&est.accion==="winsxs"&&(est.codigo!=null||est.error);
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("winsxs_title") + '</h2></div>'+
    '<div class="sistema-cab-der"><button class="btn primario" id="btnWinsxs"'+(activo||otraActiva?" disabled":"")+">"+(activo?TR("limpiando"):TR("winsxs_btn"))+"</button></div></div>";
  h+='<div class="subtitulo" style="margin-bottom:8px">' + TR("winsxs_desc") + '</div>';
  h+='<div class="winsxs-nota">' + TR("winsxs_safe_note") + '</div>';
  if(SISTEMA.msgMant&&(!est||est.accion==="winsxs")){
    h+='<div class="sistema-estado'+(SISTEMA.msgMant.charAt(0)==="\u26a0"?" error":"")+'">'+esc(SISTEMA.msgMant)+"</div>";
  }
  if(activo){
    h+='<div class="mant-activo"><span class="mant-pulso"></span><span>' + TR("winsxs_running") + '</span><span class="mant-tiempo">'+fmtMmSs(est.transcurrida_s)+"</span></div>";
  }else if(previo){
    h+='<div class="mant-resultado"><span class="badge '+(est.ok?"badge-ok":"badge-err")+'">'+(est.ok?TR("completado"):TR("error_2"))+"</span> " + TR("winsxs_done")+(est.codigo==null?"\u2014":esc(String(est.codigo)))+TR("punto_duracion")+fmtMmSs(est.duracion_s)+"</div>";
  }
  if(est&&est.accion==="winsxs"&&est.salida){
    h+='<pre class="salida-sistema" id="winsxsSalida">'+esc(est.salida)+"</pre>"+
       '<div class="mant-salida-pie"><button class="btn btn-mini" id="winsxsCopiar">' + TR("copy_out_btn") + '</button></div>';
  }else if(est&&est.accion==="winsxs"&&!activo&&est.error){
    h+='<pre class="salida-sistema">'+esc(est.error)+"</pre>";
  }
  t.innerHTML=h;
  t.querySelector("#btnWinsxs").addEventListener("click",()=>iniciarWinsxs());
  const bc=t.querySelector("#winsxsCopiar");
  if(bc)bc.addEventListener("click",async()=>{
    const pre=t.querySelector("#winsxsSalida"); if(!pre)return;
    try{
      await api("/api/copy_clipboard",{texto:pre.textContent});
      bc.textContent=TR("copiado"); bc.classList.add("copiado");
      setTimeout(()=>{bc.textContent=TR("copiar_salida");bc.classList.remove("copiado");},1200);
    }catch(e){ /* sin portapapeles: el usuario puede copiar a mano del <pre> */ }
  });
  return t;
}
async function iniciarWinsxs(){
  if(SISTEMA.pollTimer||(SISTEMA.mant&&SISTEMA.mant.activo))return;
  // Confirmación previa obligatoria: la tarea puede tardar muchísimo.
  if(!window.confirm(
    TR("winsxs_confirm_l1")+
    TR("winsxs_confirm_l2")+
    TR("winsxs_confirm_l3")+
    TR("continuar")))return;
  try{
    await api("/api/sistema/mantenimiento/iniciar",{accion:"winsxs"});
    SISTEMA.msgMant=null;
    // Estado optimista: el botón queda deshabilitado y aparece el indicador
    // activo hasta que el primer tick del polling confirme.
    SISTEMA.mant={activo:true,accion:"winsxs",etiqueta:"WinSxS (DISM StartComponentCleanup)",
      transcurrida_s:0,salida:"",error:null,codigo:null,ok:null};
    reemplazarTarjetaMant();
    iniciarPollMant();
  }catch(err){
    const msg=String(err&&err.message?err.message:err);
    if(err.status===403)SISTEMA.msgMant=mensajeError403(err);
    else if(err.status===409)SISTEMA.msgMant=TR("k")+msg; // ya hay otra tarea en curso
    else SISTEMA.msgMant=TR("winsxs_error_iniciar")+msg;
    renderTabs();
  }
}
