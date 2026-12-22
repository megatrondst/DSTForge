"use strict";
// DSTForge — punto de entrada y arranque de la interfaz.
// ---- Aviso de caché coherente con la pestaña activa (v1.3) ----------------
// «datos en caché» solo tiene sentido en las pestañas que pintan el resultado
// del escaneo (resumen/apps/carpetas) y solo mientras RES siga siendo la caché
// (RES_CACHE=true la fija hidratarUltimoEscaneo). En limpieza/red/sistema/
// actualizaciones/ajustes se oculta para no sugerir que esos datos dependen
// del escaneo; al terminar un escaneo en vivo se limpia al instante.
const TABS_CON_CACHE=["resumen","apps","carpetas"];
function actualizarAvisoCache(){
  const av=$("avisoCache");
  if(!av)return;
  const mostrar=!!RES&&RES_CACHE&&TABS_CON_CACHE.indexOf(TAB)>=0;
  av.classList.toggle("oculto",!mostrar);
}
function limpiarAvisoCache(){
  const av=$("avisoCache");
  if(!av)return;
  av.textContent="";
  av.classList.add("oculto");
}
function renderTabs(){
  if(TAB!=="sistema"&&SISTEMA.procTimer)detenerAutoProcesos();
  const cont=$("contenido"); cont.innerHTML="";
  actualizarAvisoCache();
  document.querySelectorAll(".tab").forEach(b=>b.classList.toggle("activo",b.dataset.tab===TAB));
  // Los controles de escaneo de discos solo tienen sentido en las pestañas de
  // almacenamiento: se ocultan mientras la pestaña activa es «red», «sistema»,
  // «actualizaciones» o «ajustes».
  const accEscaneo=$("accionesEscaneo");
  if(accEscaneo)accEscaneo.classList.toggle("oculto",TAB==="red"||TAB==="sistema"||TAB==="actualizaciones"||TAB==="ajustes");
  if(TAB==="red"){ renderRed(); return; }
  if(TAB==="sistema"){ renderSistema(); return; }
  if(TAB==="actualizaciones"){ renderActualizaciones(); return; }
  if(TAB==="ajustes"){ renderAjustes(); return; }
  if(!RES){
    // v2.2 lote 8: las instantáneas «Antes / Después» pueden verse y tomarse
    // incluso sin escaneo previo: se pintan solas en la pestaña Resumen.
    if(TAB==="resumen"){
      if(INST_DATA===null&&!INST_CARGANDO)cargarInstantaneas();
      renderInstantaneas();
    }
    return;
  }
  if(TAB==="resumen")renderResumen(RES);
  else if(TAB==="apps")renderApps(RES);
  else if(TAB==="carpetas"){
    renderCarpetas(RES);
    // Carga diferida del estado de pesados/duplicados (rutas sugeridas y
    // reanudación del sondeo si quedara algún análisis en curso).
    cargarEstadosAlm();
  }
  else renderLimpieza(RES);
}
function mostrarMensaje(msg,titulo){
  const cont=$("contenido"); cont.innerHTML="";
  const t=document.createElement("section"); t.className="tarjeta error-tarjeta";
  const h=document.createElement("h2"); h.textContent=titulo||TR("error_al_escanear");
  const p=document.createElement("div"); p.style.marginTop="8px"; p.textContent=msg;
  t.appendChild(h); t.appendChild(p); cont.appendChild(t);
}
let sondeo=null;
// ---- Estado coherente durante un escaneo (v1.1) ----------------------------
// Mientras hay un escaneo en curso los botones se deshabilitan y muestran el
// estado activo «Escaneando…»; la tarjeta vacía inicial («Pulsa Escanear…»)
// se reemplaza por un mensaje de progreso en curso para que la vista nunca
// mienta. Al terminar (o ante un error de lanzamiento) se restaura todo.
function txtScanBotones(id){
  return id==="btnCarpeta"?t("escanear_carpeta"):t("escanear_discos");
}
function escaneoBotonesEstado(escaneando){
  for(const id of ["btnDiscos","btnCarpeta"]){
    const b=$(id); if(!b)continue;
    b.disabled=!!escaneando;
    b.textContent=escaneando?t("escaneando"):txtScanBotones(id);
  }
}
function escaneoTarjetaProgreso(){
  const v=$("vacio");
  if(v)v.textContent=t("escaneo_en_curso");
}
function iniciarSondeo(){
  if(sondeo)return;
  escaneoBotonesEstado(true); escaneoTarjetaProgreso();
  $("progreso").classList.remove("oculto");
  $("tabs").classList.add("oculto");
  sondeo=setInterval(async()=>{
    const s=await apiGet("/api/status");
    if(s.running){
      $("estadoTxt").textContent=t("escaneo_progreso",{archivos:fmtNum(s.archivos),bytes:fmtBytes(s.bytes),actual:s.actual?" \u2014 "+s.actual:""});
      return;
    }
    clearInterval(sondeo); sondeo=null;
    $("progreso").classList.add("oculto");
    escaneoBotonesEstado(false);
    const r=await apiGet("/api/results");
    if(r.error){ mostrarMensaje(r.error); return; }
    // v1.3: el resultado es FRESCO (no caché): RES_CACHE=false y el aviso se
    // limpia y oculta al instante (renderTabs lo mantaría oculto de todos
    // modos, pero el texto no debe quedar colgado ni un segundo).
    if(r.listo&&r.resultado){ RES=r.resultado; RES_CACHE=false; limpiarAvisoCache(); SEL.clear(); LIMPIADO.clear(); AVISO_RESULTADO=null; VISTO.apps=15;VISTO.carpetas=15;VISTO.grandes=15; FILTRO.apps="";FILTRO.carpetas="";FILTRO.grandes=""; TAB="resumen"; $("tabs").classList.remove("oculto"); renderTabs(); }
  },700);
}
async function lanzar(modo,ruta){
  escaneoBotonesEstado(true); escaneoTarjetaProgreso();
  let r;
  try{ r=await api("/api/scan",{modo:modo,ruta:ruta||""}); }
  catch(err){ r={error:String(err&&err.message?err.message:err)}; }
  if(r.error){ mostrarMensaje(r.error); escaneoBotonesEstado(false); return; }
  // v2.2 lote 7: «escaneo en curso» (codigo estructurado) se traduce con
  // `be_escaneo_en_curso`; fallback limpio a `mensaje` del backend.
  if(r&&r.mensaje){ mostrarMensaje(traducirBackend(r,r.mensaje)); }
  iniciarSondeo();
}
document.querySelectorAll(".tab").forEach(b=>b.addEventListener("click",()=>{if(MODO_UI==="normal"&&b.classList&&b.classList.contains("solo-avanzado"))return;TAB=b.dataset.tab;if(TAB==="sistema")alAbrirSistema();if(TAB==="actualizaciones")alAbrirActualizaciones();renderTabs();}));
// Atajos de teclado (v1.0): Alt+1..Alt+8 cambia rápidamente entre pestañas en
// el orden del nav (Resumen, Limpieza, Sistema, Actualizaciones, Aplicaciones,
// Carpetas, Red, Ajustes). Se ignora cuando el foco está dentro de un <input>,
// <textarea> o elemento editable, para no interferir con la escritura; .click()
// reutiliza el manejador existente (incluida la carga diferida de «Sistema» y
// la consulta de estado de la cola de «Actualizaciones»).
document.addEventListener("keydown",ev=>{
  if(!ev.altKey||ev.ctrlKey||ev.metaKey)return;
  const m=/^Digit([1-8])$/.exec(ev.code||"");
  if(!m)return;
  const t=ev.target;
  if(t&&(t.tagName==="INPUT"||t.tagName==="TEXTAREA"||t.isContentEditable))return;
  const b=document.querySelectorAll(".tab")[Number(m[1])-1];
  if(b)b.click();
});
$("modalCancelar").addEventListener("click",()=>{$("modalFondo").classList.add("oculto");AVISO=null;});
// a11y: Escape cierra el modal igual que «Cancelar» (mismo efecto: oculta el
// fondo y limpia AVISO). Si el foco estaba dentro del modal, se devuelve al
// control que lo abre (#btnVaciarSel) cuando sigue en el documento.
document.addEventListener("keydown",(ev)=>{
  if(ev.key!=="Escape")return;
  const fondo=$("modalFondo");
  if(!fondo||fondo.classList.contains("oculto"))return;
  const dentro=fondo.contains(document.activeElement);
  fondo.classList.add("oculto");AVISO=null;
  if(dentro){const origen=$("btnVaciarSel");if(origen)origen.focus();}
});
$("modalConfirmar").addEventListener("click",async()=>{
  if(!AVISO||!RES)return;
  const btn=$("modalConfirmar"); btn.disabled=true; btn.textContent=t("vaciando");
  try{
    await ejecutarLimpieza(AVISO.map(r=>r.indice),null);
  }catch(err){
    // Ante cualquier error de red o de JavaScript se muestra al usuario
    // en lugar de quedarse el modal congelado en «Vaciando…».
    AVISO_RESULTADO=TR("error_al_limpiar")+(err&&err.message?err.message:String(err));
    renderTabs();
  }finally{
    $("modalFondo").classList.add("oculto"); AVISO=null;
    btn.disabled=false; btn.textContent=t("modal_confirmar");
  }
});
$("btnDiscos").addEventListener("click",()=>lanzar("discos",""));
$("btnCarpeta").addEventListener("click",()=>{
  const v=$("rutaCarpeta").value.trim();
  if(!v){ mostrarMensaje(TR("escribe_una_ruta_de_carpeta_primero"),TR("ruta_no_indicada")); return; }
  lanzar("carpeta",v);
});
// ---- Arranque instantáneo con la caché del último escaneo (v1.1) -----------
// Al abrir la app se consulta GET /api/ultimo_escaneo: si hay una instantánea
// guardada (dstforge_last_scan.json), la vista se hidrata al instante con un
// aviso discreto que deja claro que son datos en caché y que el usuario puede
// reescanear cuando quiera.
function fmtEdadCache(iso){
  const ms=Date.parse(String(iso||""));
  if(!isFinite(ms))return "";
  const min=Math.floor((Date.now()-ms)/60000);
  if(min<1)return t("cache_hace_menos_1min");
  if(min<60)return t("cache_hace",{n:fmtNum(min),u:"min"});
  const h=Math.floor(min/60);
  if(h<24)return t("cache_hace",{n:fmtNum(h),u:"h"});
  const d=new Date(ms);
  const pad=(n)=>String(n).padStart(2,"0");
  // v2.1 (I5): día/mes según el idioma activo (dd/mm/es, mm/dd/en).
  const fecha=IDIOMA==="en"
    ?pad(d.getMonth()+1)+"/"+pad(d.getDate())+"/"+d.getFullYear()
    :pad(d.getDate())+"/"+pad(d.getMonth()+1)+"/"+d.getFullYear();
  return t("cache_el",{fecha});
}
async function hidratarUltimoEscaneo(){
  let u=null;
  try{ u=await apiGet("/api/ultimo_escaneo",10000); }
  catch(e){ return; } // sin caché accesible: la app arranca como siempre
  if(!u||!u.disponible||!u.datos)return;
  RES=u.datos; RES_CACHE=true;
  $("tabs").classList.remove("oculto");
  renderTabs();
  const av=$("avisoCache");
  if(av){
    const edad=fmtEdadCache(u.timestamp);
    av.textContent=t("aviso_cache",{extra:edad?": "+edad:""});
    av.classList.remove("oculto");
  }
}
(async()=>{
  // v2.0.x: las 5 preferencias de UI se cargan PRIMERO del servidor (fuente
  // única de verdad compartida entre la instancia normal y la elevada) y se
  // aplican antes de hidratar vistas: idioma, posición de pestañas, tema y
  // modo UI ya pintan correctos en el primer render.
  await cargarPreferencias();
  aplicarPreferenciasUI();
  // v2.1 (I12): el banner de bienvenida se decide con la marca del servidor
  // (PREFS.bienvenida_vista), no con localStorage.
  crearBannerBienvenida();
  const s=await apiGet("/api/status");
  if(s.running){ iniciarSondeo(); return; }
  const r=await apiGet("/api/results");
  // v1.3: resultado persistido de un escaneo en vivo = datos FRESCOS (no
  // caché): el aviso de caché no se muestra.
  if(r.listo&&r.resultado){ RES=r.resultado; RES_CACHE=false; limpiarAvisoCache(); $("tabs").classList.remove("oculto"); renderTabs(); }
  else{ await hidratarUltimoEscaneo(); }
  // v2.0.x: auto-escaneo al arrancar. Se lee EXCLUSIVAMENTE de PREFS
  // (GET /api/ui/preferencias), nunca de localStorage; el flag en memoria
  // autoScanLanzado garantiza UN solo lanzamiento por instancia, aunque
  // exista caché reciente (dstforge_last_scan.json) o la instancia sea elevada.
  // Reutiliza exactamente el flujo del botón «Escanear todos los discos».
  if(PREFS.auto_escanear&&!autoScanLanzado){ autoScanLanzado=true; lanzar("discos",""); }
})();

// ---- Heartbeat: la pestaña viva --------------------------------------------
// El servidor cierra el proceso si deja de recibir señal (usuario cerró la
// pestaña). Se consulta cada 5 s; el margen del servidor es de 15 s.
(function(){
  function latido(){ fetch("/heartbeat",{cache:"no-store"}).catch(function(){}); }
  latido();
  setInterval(latido, 5000);
})();

// ---- Banner de bienvenida (v1.6.0, v2.1 I12) --------------------------------
// Se muestra SOLO la primera vez que se abre la app. v2.1 (I12): la marca vive
// en el servidor (ui_prefs.json, campo `bienvenida_vista`), NO en
// localStorage: así no se repite al elevar, porque la instancia elevada tiene
// data_directory propio. Se llama desde el arranque DESPUÉS de
// cargarPreferencias() (PREFS.bienvenida_vista ya leído del servidor). Todo el
// bloque va protegido: sin DOM real (tests) el banner simplemente no se crea.
function crearBannerBienvenida(){
  try{
    if(PREFS.bienvenida_vista)return;
    const main=document.querySelector("main");
    if(!main||typeof main.insertBefore!=="function")return;
    if(document.querySelector(".banner-bienvenida"))return; // ya pintado
    const b=document.createElement("div");
    b.className="banner-bienvenida";
    b.setAttribute("role","status");
    b.innerHTML='<div class="banner-bienvenida-texto"><strong data-i18n="banner_titulo">'+esc(TR("banner_titulo"))+'</strong> '+
      '<span data-i18n="banner_texto">'+esc(TR("banner_texto"))+'</span></div>';
    const cierre=document.createElement("button");
    cierre.className="btn btn-mini"; cierre.type="button"; cierre.textContent=TR("banner_entendido");
    cierre.setAttribute("data-i18n","banner_entendido");
    cierre.addEventListener("click",function(){
      PREFS.bienvenida_vista=true;
      guardarPreferencias({bienvenida_vista:true}); // fire-and-forget
      if(b.parentNode)b.parentNode.removeChild(b);
    });
    b.appendChild(cierre);
    main.insertBefore(b,main.firstChild);
  }catch(e){ /* el banner es cosmético: cualquier fallo se ignora */ }
}

// ---- Arranque del modo de interfaz Normal | Avanzado -------------------------
// v2.1 (I6): el arranque lee el modo SOLO de PREFS.modo_ui (cargado del
// servidor antes de pintar) y se cablean los botones de la píldora de la
// barra superior. Todo protegido: en entornos sin DOM real (tests) el bloque
// simplemente no hace efecto visible.
(function(){
  try{ aplicarModoUi(PREFS.modo_ui); }catch(e){ /* cosmético */ }
  try{
    document.querySelectorAll(".modo-ui-op").forEach(b=>{
      b.addEventListener("click",()=>{
        const m=(b.dataset&&b.dataset.modo)||(b.getAttribute&&b.getAttribute("data-modo"))||"avanzado";
        aplicarModoUi(m);
        // El modo se persiste en el servidor (ui_prefs.json) para que la
        // instancia elevada lo reciba al arrancar vía GET /api/ui/preferencias.
        guardarPreferencias({modo_ui:m});
      });
    });
  }catch(e){ /* cosmético */ }
})();

// ---- v2.0.x: popover de opciones (botón tuerca) ------------------------------
// Cableado de las 4 preferencias: cada cambio se aplica EN VIVO (sin recargar
// la página ni perder RES/SEL/TAB en memoria) y se persiste con un POST
// PARCIAL a /api/ui/preferencias (el backend conserva las claves ausentes).
(function(){
  try{
    const btn=$("btnOpciones"), pop=$("popoverOpciones");
    if(!btn||!pop)return;
    const abrir=(abierto)=>{
      pop.classList.toggle("oculto",!abierto);
      btn.classList.toggle("activo",abierto);
      btn.setAttribute("aria-expanded",abierto?"true":"false");
    };
    btn.addEventListener("click",(ev)=>{
      ev.stopPropagation();
      abrir(pop.classList.contains("oculto"));
    });
    // Cierre por clic fuera y por Escape.
    document.addEventListener("click",(ev)=>{
      if(pop.classList.contains("oculto"))return;
      if(pop.contains(ev.target)||btn.contains(ev.target))return;
      abrir(false);
    });
    document.addEventListener("keydown",(ev)=>{
      if(ev.key==="Escape"&&!pop.classList.contains("oculto")){ abrir(false); btn.focus(); }
    });
    // Idioma ES↔EN en vivo: repinta lo estático (data-i18n*) y la pestaña
    // activa desde RES en memoria; nunca se recarga la página.
    const segI=$("segIdioma");
    if(segI)segI.querySelectorAll(".popover-op").forEach(b=>{
      b.addEventListener("click",()=>{
        const v=b.getAttribute("data-idioma")==="en"?"en":"es";
        PREFS.idioma=v; IDIOMA=v;
        aplicarI18nEstatico();
        try{ renderTabs(); }catch(e){ /* sin datos de escaneo aún */ }
        // v2.1 (I4): la insignia/píldora de administrador de la topbar también
        // se repinta en el idioma nuevo (antes quedaba en el anterior).
        try{ pintarAdminTopbar(); }catch(e){ /* cosmético */ }
        sincronizarControlesOpciones();
        guardarPreferencias({idioma:v});
      });
    });
    // Posición de pestañas: arriba ↔ barra lateral izquierda (clase de body).
    const segP=$("segPosicion");
    if(segP)segP.querySelectorAll(".popover-op").forEach(b=>{
      b.addEventListener("click",()=>{
        const v=b.getAttribute("data-posicion")==="izquierda"?"izquierda":"arriba";
        PREFS.posicion_pestanas=v;
        try{ document.body.classList.toggle("nav-izquierda",v==="izquierda"); }catch(e){}
        sincronizarControlesOpciones();
        guardarPreferencias({posicion_pestanas:v});
      });
    });
    // Transparencia: tema sólido en vivo (clase de body) + el servidor aplica
    // o quita el Acrylic de DWM sobre la ventana real (HWND compartido).
    const ct=$("chkTransparencia");
    if(ct)ct.addEventListener("change",()=>{
      PREFS.transparencia=!!ct.checked;
      try{ document.body.classList.toggle("sin-transparencia",!PREFS.transparencia); }catch(e){}
      guardarPreferencias({transparencia:PREFS.transparencia});
    });
    // Auto-escaneo al iniciar: se persiste y se leerá del servidor en el
    // próximo arranque (la instancia normal Y la elevada).
    const ca=$("chkAutoEscanear");
    if(ca)ca.addEventListener("change",()=>{
      PREFS.auto_escanear=!!ca.checked;
      guardarPreferencias({auto_escanear:PREFS.auto_escanear});
    });
    // v2.5: minimizar a la bandeja. El servidor crea/oculta el icono EN VIVO
    // (mismo en_hilo_principal que el Acrylic): no hace falta reiniciar nada.
    const cb=$("chkMinimizarBandeja");
    if(cb)cb.addEventListener("change",()=>{
      PREFS.minimizar_a_bandeja=!!cb.checked;
      sincronizarControlesOpciones();
      guardarPreferencias({minimizar_a_bandeja:PREFS.minimizar_a_bandeja});
    });
  }catch(e){ /* el popover es cosmético: nunca romper el arranque */ }
})();

// ---- v2.0.x: estado de administrador en la topbar (arranque) -----------------
// Consulta única GET /api/info al cargar la página: pinta la insignia
// «Administrador» (es_admin===true) o el botón «Modo administrador»
// (es_admin===false). Al abrir la pestaña Sistema se vuelve a consultar.
(async()=>{
  try{ SISTEMA.info=await apiGet("/api/info",10000); }
  catch(e){ SISTEMA.info={admin:null,es_admin:null}; }
  pintarAdminTopbar();
})();

// Sincroniza --topbar-h con la altura real del <header class="topbar"> para
// que .tabs (arriba o lateral izquierda) nunca solape ni quede tapada cuando
// el encabezado salta a 2 filas en anchos intermedios o al cambiar de idioma.
(function(){
  try{
    const hdr=document.querySelector("header.topbar");
    if(!hdr)return;
    const sync=()=>{
      const h=Math.ceil(hdr.getBoundingClientRect().height);
      if(h>0)document.documentElement.style.setProperty("--topbar-h",h+"px");
    };
    sync();
    if(typeof ResizeObserver==="function"){
      new ResizeObserver(sync).observe(hdr);
    }
    window.addEventListener("resize",sync);
  }catch(e){}
})();
