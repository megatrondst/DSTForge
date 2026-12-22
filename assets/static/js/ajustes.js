"use strict";
// DSTForge — pestaña Ajustes (energía, restauración, tweaks, perfiles, exportar/importar, actualizaciones in-app, bloatware y datos).
// ---- Pestaña «Ajustes» (energía, puntos de restauración y tweaks) ----------
// Independiente del escaneo: se puede usar sin haber escaneado discos.
// Estado persistente: sobrevive a los re-renderizados (toggles, polling de
// puntos de restauración) sin repetir peticiones. Todos los banderos de
// carga vuelven a false en finally (nunca se congela la vista).
const AJUSTES={estado:null,cargandoEstado:false,restauracion:null,cargandoRest:false,
  // v2.0.x: el mensaje de éxito/error es POR TARJETA — msgEnergia («Energía y
  // arranque»), msgTweaks («Ajustes de Windows 11») y msgRest («Puntos de
  // restauración»). Antes un único AJUSTES.msg se pintaba duplicado en las
  // tarjetas de energía y de tweaks.
  msgEnergia:null,msgTweaks:null,msgRest:null,descPunto:"",pollTimer:null,pollActivo:false,
  ocupadoEnergia:null,ocupadoTweak:null,ocupadoRestaurar:false,
  // v2.3: perfiles rápidos (catálogo del backend) y exportar/importar
  // configuración (.json). importVista: {datos, incluirHist} del archivo
  // elegido pendiente de confirmar; ocupadoPerfil/ocupadoImport evitan dobles clics.
  msgConfig:null,msgPerfiles:null,perfiles:null,cargandoPerfiles:false,
  ocupadoPerfil:null,importVista:null,ocupadoImport:false};
// v1.7.0: limpiador opcional de bloatware AppX (catálogo CERRADO del
// backend). data:null = aún no se ha pulsado «Comprobar instaladas»; se
// carga solo a petición (Get-AppxPackage es costoso), nunca automáticamente.
const BLOAT={data:null,cargando:false,msg:null,msgStore:null,quitando:null,reinstalando:null};
// GUID del plan «Máximo rendimiento» (Ultimate Performance): si no está en
// la lista se ofrece el botón para desbloquearlo.
const AJ_GUID_ULTIMATE="e9a42b02-d5df-448d-aa00-03f14749eb61";
function renderAjustes(){
  const cont=$("contenido");
  cont.appendChild(renderAjustesEnergia());
  cont.appendChild(renderAjustesRestauracion());
  cont.appendChild(renderAjustesPerfiles());
  cont.appendChild(renderAjustesTweaks());
  cont.appendChild(renderAjustesBloatware());
  cont.appendChild(renderAjustesConfig());
  cont.appendChild(renderAjustesVersiones());
  cont.appendChild(renderAjustesDatos());
  // Carga diferida: solo si aún no se han cargado (evita repetir peticiones
  // al re-renderizar tras una acción). Los errores se guardan en el propio
  // estado: no producen bucles de reintento.
  if(!AJUSTES.estado&&!AJUSTES.cargandoEstado)cargarAjustesEstado();
  if(!AJUSTES.restauracion&&!AJUSTES.cargandoRest)cargarRestauracion();
  if(!AJUSTES.perfiles&&!AJUSTES.cargandoPerfiles)cargarPerfiles();
  if(!DATOS.info&&!DATOS.cargando)cargarDatosInfo();
  // Si quedaba una creación de punto en curso (p. ej. tras recargar la
  // página), se retoma el sondeo automáticamente.
  if(AJUSTES.pollActivo&&!AJUSTES.pollTimer)iniciarPollPunto();
}
function alAbrirAjustes(){
  if(!AJUSTES.estado&&!AJUSTES.cargandoEstado)cargarAjustesEstado();
  if(!AJUSTES.restauracion&&!AJUSTES.cargandoRest)cargarRestauracion();
  if(!AJUSTES.perfiles&&!AJUSTES.cargandoPerfiles)cargarPerfiles();
  if(!DATOS.info&&!DATOS.cargando)cargarDatosInfo();
}
async function cargarAjustesEstado(){
  if(AJUSTES.cargandoEstado)return; // ya hay una consulta en curso
  AJUSTES.cargandoEstado=true;
  try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* el repintado no debe congelar */ }
  try{
    AJUSTES.estado=await apiGet("/api/ajustes/estado",60000);
  }catch(err){
    AJUSTES.estado={ok:false,error:String(err&&err.message?err.message:err)};
  }finally{
    AJUSTES.cargandoEstado=false;
    try{ if(TAB==="ajustes")renderTabs(); }
    catch(e){ /* el repintado nunca debe dejar la pestaña congelada */ }
  }
}
async function cargarRestauracion(){
  if(AJUSTES.cargandoRest)return; // ya hay una consulta en curso
  AJUSTES.cargandoRest=true;
  try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  try{
    AJUSTES.restauracion=await apiGet("/api/ajustes/restauracion",90000);
  }catch(err){
    AJUSTES.restauracion={ok:false,puntos:[],error:String(err&&err.message?err.message:err)};
  }finally{
    AJUSTES.cargandoRest=false;
    try{ if(TAB==="ajustes")renderTabs(); }
    catch(e){ /* idem */ }
  }
}
// ---- Tarjeta 1: Energía y arranque -----------------------------------------
const PLAN_TXT={"Equilibrado":"plan_equilibrado","Máximo rendimiento":"plan_maximo","Ahorro de batería":"plan_ahorro","Alto rendimiento":"plan_alto_rendimiento"};
function planTxt(n){const k=PLAN_TXT[n];return k?TR(k):(n||"");}
function renderAjustesEnergia(){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="ajustesEnergiaTarjeta";
  const cab=document.createElement("div"); cab.className="sistema-cab";
  const izq=document.createElement("div"); izq.className="sistema-cab-izq";
  const h2=document.createElement("h2"); h2.textContent=TR("energia_arranque");
  izq.appendChild(h2);
  const der=document.createElement("div"); der.className="sistema-cab-der";
  const bAct=document.createElement("button"); bAct.className="btn btn-mini";
  bAct.textContent=TR("actualizar");
  bAct.addEventListener("click",()=>{ AJUSTES.msgEnergia=null; cargarAjustesEstado(); });
  der.appendChild(bAct);
  cab.appendChild(izq); cab.appendChild(der);
  t.appendChild(cab);
  const est=AJUSTES.estado;
  if(AJUSTES.msgEnergia){
    const m=document.createElement("div");
    m.className="sistema-estado"+(AJUSTES.msgEnergia.charAt(0)==="⚠"?" error":"");
    m.textContent=AJUSTES.msgEnergia; t.appendChild(m);
  }
  if(AJUSTES.cargandoEstado&&!est){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("consultando_los_planes_de_energia"); t.appendChild(p);
    return t;
  }
  if(!est||est.ok===false){
    const p=document.createElement("div");
    p.className="sistema-estado error";
    p.textContent=TR("no_se_pudo_leer_la_configuracion_de_energia")+
      ((est&&est.error)||TR("error_desconocido"));
    t.appendChild(p); return t;
  }
  const energia=est.energia||{};
  const planes=energia.planes||[];
  const bloqueado=!!AJUSTES.ocupadoEnergia;
  // Selector de plan de energía + activación al cambiar.
  const filaPlan=document.createElement("div"); filaPlan.className="barra-seleccion alm-ctrl";
  const lblPlan=document.createElement("label"); lblPlan.className="alm-lbl";
  lblPlan.textContent=TR("plan_de_energia"); lblPlan.htmlFor="ajustesPlanSel";
  const sel=document.createElement("select"); sel.id="ajustesPlanSel"; sel.className="alm-sel";
  for(const p of planes){
    const o=document.createElement("option"); o.value=p.guid;
    o.textContent=planTxt(p.nombre)||p.guid; sel.appendChild(o);
  }
  sel.value=energia.plan_activo||"";
  if(!planes.length){ sel.disabled=true; }
  sel.addEventListener("change",()=>cambiarPlanEnergia(sel.value,sel));
  const bUlt=document.createElement("button"); bUlt.className="btn btn-mini";
  bUlt.id="btnDesbloquearUltimate"; bUlt.textContent=TR("desbloquear_maximo_rendimiento");
  bUlt.title=TR("anade_el_plan_oculto_maximo_rendimiento_ultimate");
  // Si el plan ya existe (por GUID plantilla o por nombre: -duplicatescheme
  // crea un GUID nuevo, p. ej. «6010a62b-… (Ultimate Performance)»), el botón
  // NO desaparece: se deshabilita con texto claro para evitar duplicados.
  if(energia.ultimate_presente){
    bUlt.textContent=TR("maximo_rendimiento_disponible");
    bUlt.title=TR("el_plan_maximo_rendimiento_ultimate_performance");
  }
  bUlt.disabled=bloqueado||!!energia.ultimate_presente;
  bUlt.addEventListener("click",()=>desbloquearUltimate(bUlt));
  filaPlan.appendChild(lblPlan); filaPlan.appendChild(sel); filaPlan.appendChild(bUlt);
  t.appendChild(filaPlan);
  if(energia.error){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("no_se_pudieron_listar_los_planes")+energia.error;
    t.appendChild(p);
  }
  // Hibernación: estado + tamaño real de hiberfil.sys + conmutación.
  const hib=est.hibernacion||{};
  const filaHib=document.createElement("div"); filaHib.className="barra-seleccion alm-ctrl";
  const txtHib=document.createElement("span"); txtHib.className="alm-lbl";
  const tam=hib.hiberfil_bytes!=null?(" ("+fmtBytes(hib.hiberfil_bytes)+")"):"";
  txtHib.textContent=TR("hibernacion")+(hib.activa?TR("activada"):TR("desactivada"))+tam;
  const bHib=document.createElement("button"); bHib.className="btn btn-mini";
  bHib.textContent=hib.activa?TR("desactivar_hibernacion"):TR("habilitar_hibernacion");
  bHib.disabled=bloqueado;
  bHib.addEventListener("click",()=>cambiarHibernacion(!hib.activa,bHib));
  filaHib.appendChild(txtHib); filaHib.appendChild(bHib);
  t.appendChild(filaHib);
  // Inicio rápido (HiberbootEnabled).
  const ir=est.inicio_rapido||{};
  const filaIr=document.createElement("div"); filaIr.className="barra-seleccion alm-ctrl";
  const txtIr=document.createElement("span"); txtIr.className="alm-lbl";
  txtIr.textContent=TR("inicio_rapido")+(ir.activado==null?TR("val_desconocido"):(ir.activado?TR("val_activado"):TR("val_desactivado")));
  const bIr=document.createElement("button"); bIr.className="btn btn-mini";
  bIr.textContent=ir.activado?TR("desactivar_inicio_rapido"):TR("activar_inicio_rapido");
  bIr.disabled=bloqueado;
  bIr.addEventListener("click",()=>cambiarInicioRapido(ir.activado?0:1,bIr));
  filaIr.appendChild(txtIr); filaIr.appendChild(bIr);
  t.appendChild(filaIr);
  if(est.admin===false){
    const nota=document.createElement("div"); nota.className="sistema-aviso";
    nota.textContent=TR("sin_privilegios_de_administrador_los_cambios_de");
    t.appendChild(nota);
  }
  return t;
}
async function cambiarPlanEnergia(guid,sel){
  if(!guid||AJUSTES.ocupadoEnergia)return;
  AJUSTES.ocupadoEnergia="plan"; sel.disabled=true;
  try{
    const r=await api("/api/ajustes/energia/plan",{guid});
    AJUSTES.msgEnergia=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
    await cargarAjustesEstado();
  }catch(err){
    AJUSTES.msgEnergia=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    AJUSTES.ocupadoEnergia=null;
    if(TAB==="ajustes")renderTabs();
  }
}
async function desbloquearUltimate(btn){
  if(AJUSTES.ocupadoEnergia)return;
  AJUSTES.ocupadoEnergia="ultimate"; btn.disabled=true; btn.textContent=TR("prog_desbloqueando");
  try{
    const r=await api("/api/ajustes/energia/desbloquear_maximo",{});
    AJUSTES.msgEnergia=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
    await cargarAjustesEstado();
  }catch(err){
    AJUSTES.msgEnergia=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    AJUSTES.ocupadoEnergia=null;
    if(TAB==="ajustes")renderTabs();
  }
}
async function cambiarHibernacion(habilitar,btn){
  if(AJUSTES.ocupadoEnergia)return;
  const tam=AJUSTES.estado&&AJUSTES.estado.hibernacion&&
    AJUSTES.estado.hibernacion.hiberfil_bytes;
  const tamTxt=tam!=null?(TR("ocupa_actualmente")+fmtBytes(tam)+
    (habilitar?TR("se_volvera_a_crear"):TR("se_liberara_al_desactivarla"))):".";
  if(!window.confirm((habilitar
    ?TR("se_habilitara_la_hibernacion_powercfg_h_on")
    :TR("se_desactivara_la_hibernacion_y_se_eliminara_c_h"))+
    tamTxt+TR("continuar_2")))return;
  AJUSTES.ocupadoEnergia="hibernacion"; btn.disabled=true;
  btn.textContent=TR("aplicando");
  try{
    const r=await api("/api/ajustes/energia/hibernacion",{habilitar});
    AJUSTES.msgEnergia=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
    await cargarAjustesEstado();
  }catch(err){
    AJUSTES.msgEnergia=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    AJUSTES.ocupadoEnergia=null;
    if(TAB==="ajustes")renderTabs();
  }
}
async function cambiarInicioRapido(valor,btn){
  if(AJUSTES.ocupadoEnergia)return;
  AJUSTES.ocupadoEnergia="inicioRapido"; btn.disabled=true; btn.textContent=TR("aplicando");
  try{
    const r=await api("/api/ajustes/energia/inicio_rapido",{valor});
    AJUSTES.msgEnergia=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
    await cargarAjustesEstado();
  }catch(err){
    AJUSTES.msgEnergia=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    AJUSTES.ocupadoEnergia=null;
    if(TAB==="ajustes")renderTabs();
  }
}
// ---- Tarjeta 2: Puntos de restauración --------------------------------------
function renderAjustesRestauracion(){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="ajustesRestauracionTarjeta";
  const cab=document.createElement("div"); cab.className="sistema-cab";
  const izq=document.createElement("div"); izq.className="sistema-cab-izq";
  const h2=document.createElement("h2"); h2.textContent=TR("rest_title");
  izq.appendChild(h2);
  const der=document.createElement("div"); der.className="sistema-cab-der";
  const bAct=document.createElement("button"); bAct.className="btn btn-mini";
  bAct.textContent=TR("actualizar");
  bAct.addEventListener("click",()=>{ AJUSTES.msgRest=null; cargarRestauracion(); });
  der.appendChild(bAct);
  cab.appendChild(izq); cab.appendChild(der);
  t.appendChild(cab);
  const sub=document.createElement("div"); sub.className="subtitulo";
  sub.textContent=TR("crea_y_consulta_los_puntos_de_restauracion_de_wi");
  t.appendChild(sub);
  if(AJUSTES.pollActivo){
    const act=document.createElement("div"); act.className="mant-activo";
    const pulso=document.createElement("span"); pulso.className="mant-pulso";
    const txt=document.createElement("span");
    txt.textContent=TR("creando_punto_de_restauracion");
    act.appendChild(pulso); act.appendChild(txt);
    t.appendChild(act);
  }
  if(AJUSTES.msgRest){
    const m=document.createElement("div");
    m.className="sistema-estado"+(AJUSTES.msgRest.charAt(0)==="⚠"?" error":"");
    m.textContent=AJUSTES.msgRest; t.appendChild(m);
  }
  // Input de descripción opcional + botón «Crear punto ahora».
  const fila=document.createElement("div"); fila.className="barra-seleccion alm-ctrl";
  const lbl=document.createElement("label"); lbl.className="alm-lbl";
  lbl.textContent=TR("descripcion_opcional"); lbl.htmlFor="ajustesDescPunto";
  const inp=document.createElement("input"); inp.id="ajustesDescPunto";
  inp.type="text"; inp.className="alm-input";
  inp.placeholder=TR("p_ej_antes_de_actualizar_drivers");
  inp.value=AJUSTES.descPunto;
  inp.disabled=AJUSTES.pollActivo;
  inp.addEventListener("input",()=>{ AJUSTES.descPunto=inp.value; });
  const btn=document.createElement("button"); btn.id="btnCrearPunto";
  btn.className="btn primario"; btn.textContent=TR("crear_punto_ahora");
  btn.disabled=AJUSTES.pollActivo;
  btn.addEventListener("click",()=>crearPuntoRestauracion(btn));
  // v2.0.x: el antiguo botón de la tarjeta «Punto de respaldo rápido» vive
  // ahora en esta barra de acciones (misma endpoint /api/ajustes/punto_restauracion).
  const btnRap=document.createElement("button"); btnRap.id="btnPuntoRapido";
  btnRap.className="btn"; btnRap.textContent=TR("respaldo_rapido");
  btnRap.title=TR("crea_en_un_clic_el_punto_dstforge_respaldo_tipo_mo");
  btnRap.disabled=AJUSTES.pollActivo;
  btnRap.addEventListener("click",()=>crearPuntoRapido(btnRap));
  fila.appendChild(lbl); fila.appendChild(inp); fila.appendChild(btn); fila.appendChild(btnRap);
  t.appendChild(fila);
  // Resumen del espacio de Protección del sistema.
  const rest=AJUSTES.restauracion;
  const resumen=document.createElement("div"); resumen.className="alm-resumen";
  if(AJUSTES.cargandoRest&&!rest){
    resumen.textContent=TR("consultando_los_puntos_de_restauracion");
  }else if(!rest||rest.ok===false){
    resumen.textContent=TR("no_se_pudieron_leer_los_puntos")+
      ((rest&&rest.error)||TR("error_desconocido"));
  }else{
    const esp=rest.espacio||{};
    const partes=[];
    if(esp.usado_bytes!=null)partes.push(TR("usado_2")+fmtBytes(esp.usado_bytes));
    if(esp.asignado_bytes!=null)partes.push(TR("asignado_2")+fmtBytes(esp.asignado_bytes));
    const sinDatos=partes.length?partes.join(" · ")
      :(rest.admin===true?TR("proteccion_sin_espacio_asignado")
        :TR("sin_datos_de_espacio_ejecuta_dstforge_como_adminis"));
    resumen.textContent=TR("proteccion_del_sistema")+sinDatos+
      TRP("puntos_disponibles_2",(rest.puntos||[]).length,{n:(rest.puntos||[]).length});
  }
  t.appendChild(resumen);
  // Tabla de puntos existentes: Nº | Fecha | Descripción.
  const tabla=document.createElement("table"); tabla.className="tabla-rest";
  const thead=document.createElement("thead");
  const hrow=document.createElement("tr");
  for(const c of [TR("n"),TR("fecha"),TR("descripcion")]){
    const th=document.createElement("th"); th.textContent=c; hrow.appendChild(th);
  }
  thead.appendChild(hrow); tabla.appendChild(thead);
  const tbody=document.createElement("tbody");
  const puntos=(rest&&rest.ok&&rest.puntos)||[];
  if(!puntos.length){
    const tr=document.createElement("tr");
    const td=document.createElement("td"); td.className="td-vacio";
    td.colSpan=3;
    td.textContent=AJUSTES.cargandoRest?TR("consultando"):TR("no_hay_puntos_de_restauracion_disponibles");
    tr.appendChild(td); tbody.appendChild(tr);
  }else{
    for(const p of puntos){
      const tr=document.createElement("tr");
      const tdN=document.createElement("td");
      tdN.textContent=p.numero==null?"—":String(p.numero);
      const tdF=document.createElement("td"); tdF.className="td-fecha";
      tdF.textContent=p.fecha||"—";
      const tdD=document.createElement("td"); tdD.textContent=p.descripcion||TR("sin_descripcion");
      tr.appendChild(tdN); tr.appendChild(tdF); tr.appendChild(tdD);
      tbody.appendChild(tr);
    }
  }
  tabla.appendChild(tbody); t.appendChild(tabla);
  return t;
}
async function crearPuntoRestauracion(btn){
  if(AJUSTES.pollActivo)return;
  btn.disabled=true; btn.textContent=TR("prog_creando");
  try{
    const r=await api("/api/ajustes/restauracion/crear",
                      {descripcion:AJUSTES.descPunto||""});
    if(r.ok){
      AJUSTES.msgRest=null; AJUSTES.pollActivo=true;
      iniciarPollPunto();
      if(TAB==="ajustes")renderTabs();
    }else{
      AJUSTES.msgRest=TR("k")+(r.mensaje||r.error||"");
      if(TAB==="ajustes")renderTabs();
    }
  }catch(err){
    AJUSTES.msgRest=TR("k")+(err&&err.message?err.message:String(err));
    if(TAB==="ajustes")renderTabs();
  }finally{
    btn.disabled=false; btn.textContent=TR("crear_punto_ahora");
  }
}
function iniciarPollPunto(){
  if(AJUSTES.pollTimer)return;
  AJUSTES.pollTimer=setInterval(tickPunto,2000);
}
function detenerPollPunto(){
  if(AJUSTES.pollTimer){ clearInterval(AJUSTES.pollTimer); AJUSTES.pollTimer=null; }
}
async function tickPunto(){
  let r;
  try{
    r=await apiGet("/api/ajustes/restauracion/estado");
  }catch(err){
    detenerPollPunto(); AJUSTES.pollActivo=false;
    AJUSTES.msgRest=TR("error_al_sondear_la_creacion_del_punto")+
      (err&&err.message?err.message:String(err));
    if(TAB==="ajustes")renderTabs();
    return;
  }
  const est=(r&&r.estado)||{};
  if(est.activo)return; // todavía crea: el próximo tick informará
  detenerPollPunto(); AJUSTES.pollActivo=false;
  AJUSTES.msgRest=(est.ok?"✓ ":TR("k"))+(est.mensaje||"");
  await cargarRestauracion(); // refresca la tabla con el punto nuevo
}
// ---- Punto «DSTForge Respaldo» de 1 clic (v2.0.x) -------------------------------
// v2.0.x: la tarjeta propia «Punto de respaldo rápido» se ELIMINÓ (era
// redundante): su botón «Respaldo rápido «DSTForge»» vive en la barra de
// acciones de «Puntos de restauración». Mismo endpoint POST
// /api/ajustes/punto_restauracion (CHECKPOINT COMPLETO: exige administrador —
// 403 limpio si no lo hay) y sondeo del progreso con la maquinaria existente
// (AJUSTES.pollActivo + iniciarPollPunto, GET /api/ajustes/restauracion/estado).
async function crearPuntoRapido(btn){
  if(AJUSTES.pollActivo)return;
  if(!window.confirm(TR("se_creara_el_punto_de_restauracion_dstforge_respal")))return;
  btn.disabled=true; btn.textContent=TR("prog_creando");
  try{
    const r=await api("/api/ajustes/punto_restauracion",{});
    if(r.ok){
      AJUSTES.msgRest=null; AJUSTES.pollActivo=true;
      iniciarPollPunto();
      if(TAB==="ajustes")renderTabs();
      return;
    }
    AJUSTES.msgRest=TR("k")+(r.mensaje||r.error||"");
    if(TAB==="ajustes")renderTabs();
  }catch(err){
    // v2.0.x: 403 con codigo explícito — «requiere_admin» (elevación) se
    // distingue de «origen_bloqueado»/«token_invalido» (gate CSRF).
    AJUSTES.msgRest=err&&err.status===403?mensajeError403(err):TR("k")+(err&&err.message?err.message:String(err));
    if(TAB==="ajustes")renderTabs();
  }finally{
    btn.disabled=false; btn.textContent=TR("respaldo_rapido_dstforge");
  }
}
// ---- Tarjeta 3: Ajustes de Windows 11 (reversibles) -------------------------
const TWEAK_I18N={
  telemetria_basica:{t:"tweak_telemetria_t",d:"tweak_telemetria_d"},
  busqueda_web:{t:"tweak_busqueda_web_t",d:"tweak_busqueda_web_d"},
  sugerencias_inicio:{t:"tweak_sugerencias_t",d:"tweak_sugerencias_d"},
  menu_contextual:{t:"tweak_menu_contextual_t",d:"tweak_menu_contextual_d"},
  modo_juego:{t:"tweak_modo_juego_t",d:"tweak_modo_juego_d"},
  hags:{t:"tweak_hags_t",d:"tweak_hags_d"},
  sin_publicidad_inicio:{t:"tweak_sin_publicidad_t",d:"tweak_sin_publicidad_d"},
  sin_historial_actividad:{t:"tweak_sin_historial_t",d:"tweak_sin_historial_d"},
  desactivar_copilot:{t:"tweak_copilot_t",d:"tweak_copilot_d"},
  desactivar_recall:{t:"tweak_recall_t",d:"tweak_recall_d"},
  reducir_efectos_visuales:{t:"tweak_efectos_t",d:"tweak_efectos_d"}
};
const TWEAK_CAT_KEYS={"Rendimiento":"cat_rendimiento","Privacidad":"cat_privacidad","Windows AI":"cat_windows_ai","Interfaz":"cat_interfaz"};
function tweakTxt(tw,campo){
  const m=tw&&TWEAK_I18N[tw.id];
  const k=m&&m[campo==="titulo"?"t":"d"];
  if(k)return TR(k);
  return (tw&&tw[campo])||"";
}
function renderAjustesTweaks(){
  const t=document.createElement("section");
  t.className="tarjeta solo-avanzado"; t.id="ajustesTweaksTarjeta";
  const cab=document.createElement("div"); cab.className="sistema-cab";
  const izq=document.createElement("div"); izq.className="sistema-cab-izq";
  const h2=document.createElement("h2"); h2.textContent=TR("tweaks_title");
  izq.appendChild(h2);
  const der=document.createElement("div"); der.className="sistema-cab-der";
  const bRest=document.createElement("button"); bRest.className="btn btn-mini";
  bRest.id="btnRestaurarTweaks"; bRest.textContent=TR("restaurar_valores_originales");
  bRest.title=TR("devuelve_todos_los_ajustes_al_estado_exacto_ante");
  bRest.disabled=AJUSTES.ocupadoRestaurar||AJUSTES.ocupadoTweak!=null;
  bRest.addEventListener("click",()=>restaurarTweaks(bRest));
  const bAct=document.createElement("button"); bAct.className="btn btn-mini";
  bAct.textContent=TR("actualizar");
  bAct.addEventListener("click",()=>{ AJUSTES.msgTweaks=null; cargarAjustesEstado(); });
  der.appendChild(bRest); der.appendChild(bAct);
  cab.appendChild(izq); cab.appendChild(der);
  t.appendChild(cab);
  const sub=document.createElement("div"); sub.className="subtitulo";
  sub.textContent=TR("cambios_practicos_y_reversibles_cada_ajuste_resp");
  t.appendChild(sub);
  if(AJUSTES.msgTweaks){
    const m=document.createElement("div");
    m.className="sistema-estado"+(AJUSTES.msgTweaks.charAt(0)==="⚠"?" error":"");
    m.textContent=AJUSTES.msgTweaks; t.appendChild(m);
  }
  const est=AJUSTES.estado;
  if(AJUSTES.cargandoEstado&&!est){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("consultando_el_estado_de_los_ajustes"); t.appendChild(p);
    return t;
  }
  if(!est||est.ok===false){
    const p=document.createElement("div"); p.className="sistema-estado error";
    p.textContent=TR("no_se_pudo_leer_el_estado_de_los_ajustes")+
      ((est&&est.error)||TR("error_desconocido"));
    t.appendChild(p); return t;
  }
  const tweaks=est.tweaks||[];
  // v1.7.0: agrupar por categoria (Rendimiento, Privacidad, Windows AI, Interfaz);
  // categorias fuera de la lista van al final en orden alfabetico.
  const ORDEN_CATS=["Rendimiento","Privacidad","Windows AI","Interfaz"];
  const cats=ORDEN_CATS.filter(c=>tweaks.some(tw=>(tw.categoria||"Interfaz")===c));
  for(const extra of [...new Set(tweaks.map(tw=>tw.categoria||"Interfaz"))].sort()){
    if(!cats.includes(extra))cats.push(extra);
  }
  for(const cat of cats){
    const cabCat=document.createElement("div"); cabCat.className="ajuste-categoria";
    cabCat.textContent=TWEAK_CAT_KEYS[cat]?TR(TWEAK_CAT_KEYS[cat]):cat;
    t.appendChild(cabCat);
    for(const tw of tweaks){
      if((tw.categoria||"Interfaz")!==cat)continue;
      const fila=document.createElement("div"); fila.className="ajuste-fila";
      const info=document.createElement("div"); info.className="ajuste-info";
      const tit=document.createElement("div"); tit.className="ajuste-titulo";
      const nom=document.createElement("span"); nom.textContent=tweakTxt(tw,"titulo")||tw.id;
      tit.appendChild(nom);
      if(tw.requiere_reinicio==="sistema"){
        const b=document.createElement("span"); b.className="badge badge-warn";
        b.textContent=TR("requiere_reiniciar_el_sistema");
        b.title=TR("el_surte_efecto_tras_reiniciar_el_equipo");
        tit.appendChild(b);
      }else if(tw.requiere_reinicio==="explorer"){
        const b=document.createElement("span"); b.className="badge badge-info";
        b.textContent=TR("requiere_reiniciar_explorer");
        b.title=TR("reinicia_explorer_exe_para_que_surta_efecto");
        tit.appendChild(b);
      }
      if(tw.requiere_admin){
        const b=document.createElement("span"); b.className="badge badge-muted";
        b.textContent=TR("admin_badge");
        b.title=TR("escribir_esta_directiva_requiere_privilegios_de");
        tit.appendChild(b);
      }
      const desc=document.createElement("div"); desc.className="ajuste-desc";
      desc.textContent=tweakTxt(tw,"descripcion");
      info.appendChild(tit); info.appendChild(desc);
      const ctrl=document.createElement("div"); ctrl.className="ajuste-ctrl";
      const badge=document.createElement("span");
      // v1.7.0: badge simplificado — Aplicado / Por defecto
      if(tw.activado){ badge.className="badge badge-ok"; badge.textContent=TR("aplicado"); }
      else{ badge.className="badge badge-muted"; badge.textContent=TR("por_defecto"); }
      if(tw.respaldado){
        badge.title=TR("estado_original_respaldado_en_dstforge_tweaks_back");
      }
      const btn=document.createElement("button"); btn.className="btn btn-mini";
      btn.textContent=tw.activado?TR("desactivar"):TR("activar");
      btn.disabled=AJUSTES.ocupadoTweak!=null||AJUSTES.ocupadoRestaurar;
      btn.addEventListener("click",()=>toggleAjuste(tw.id,!tw.activado,btn));
      ctrl.appendChild(badge); ctrl.appendChild(btn);
      if(tw.id==="menu_contextual"){
        // v1.3: el menu contextual clasico requiere reiniciar Explorer para
        // surtir efecto; boton directo al Centro de Rescate (POST
        // /api/sistema/rescate con confirmacion).
        const bEx=document.createElement("button"); bEx.className="btn btn-mini";
        bEx.id="btnExplorerAhora";
        bEx.textContent=TR("reiniciar_explorer_ahora");
        bEx.title=TR("reinicia_explorer_exe_ya_para_que_el_menu_contex");
        bEx.disabled=AJUSTES.ocupadoTweak!=null||AJUSTES.ocupadoRestaurar||SISTEMA.ocupadoRescate;
        bEx.addEventListener("click",()=>reiniciarExplorerAjustes(bEx));
        ctrl.appendChild(bEx);
      }
      fila.appendChild(info); fila.appendChild(ctrl);
      t.appendChild(fila);
    }
  }
  if(est.admin===false){
    const nota=document.createElement("div"); nota.className="sistema-aviso";
    nota.textContent=TR("sin_privilegios_de_administrador_algunas_directi");
    t.appendChild(nota);
  }
  return t;
}
async function toggleAjuste(id,activar,btn){
  if(AJUSTES.ocupadoTweak||AJUSTES.ocupadoRestaurar)return;
  AJUSTES.ocupadoTweak=id;
  if(btn){ btn.disabled=true; btn.textContent=TR("aplicando"); }
  try{
    const r=await api("/api/ajustes/tweaks/toggle",{id,activar});
    AJUSTES.msgTweaks=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
    await cargarAjustesEstado(); // refresca el estado real de todos los ajustes
  }catch(err){
    // v2.0.x: error limpio POR AJUSTE — se nombra el ajuste concreto y se
    // distingue la causa con el `codigo` explícito del backend:
    //   requiere_admin   → el tweak escribe directivas en HKLM y exige
    //                      elevación (NO es un fallo de seguridad).
    //   origen_bloqueado → gate CSRF (Host/Origin/Content-Type); tampoco es
    //                      un problema de permisos.
    //   token_invalido   → sesión caducada: recargar la página.
    const tw=((AJUSTES.estado&&AJUSTES.estado.tweaks)||[]).find(x=>x&&x.id===id);
    const nom=(tw&&tweakTxt(tw,"titulo"))||id;
    const texto=String(err&&err.message?err.message:err);
    const cod=(err&&err.status===403&&err.datos)?err.datos.codigo:null;
    if(cod==="requiere_admin")AJUSTES.msgTweaks=TR("err_quote_open")+nom+TR("tweak_err_admin_tail")+texto;
    else if(cod==="origen_bloqueado")AJUSTES.msgTweaks=TR("err_quote_open")+nom+TR("peticion_rechazada_por_seguridad_origen_contenid");
    else if(cod==="token_invalido")AJUSTES.msgTweaks=TR("err_quote_open")+nom+TR("sesion_caducada_recarga_la_pagina_e_intentalo_de");
    else AJUSTES.msgTweaks=TR("err_quote_open")+nom+TR("tweak_err_tail")+texto;
  }finally{
    AJUSTES.ocupadoTweak=null;
    if(TAB==="ajustes")renderTabs();
  }
}
async function restaurarTweaks(btn){
  if(AJUSTES.ocupadoTweak||AJUSTES.ocupadoRestaurar)return;
  if(!window.confirm(TR("se_restauraran_los_valores_originales_de_todos_l")))return;
  AJUSTES.ocupadoRestaurar=true;
  if(btn){ btn.disabled=true; btn.textContent=TR("restaurando"); }
  try{
    const r=await api("/api/ajustes/tweaks/restaurar_todo",{});
    AJUSTES.msgTweaks=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
    await cargarAjustesEstado();
  }catch(err){
    AJUSTES.msgTweaks=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    AJUSTES.ocupadoRestaurar=false;
    if(TAB==="ajustes")renderTabs();
  }
}
// v1.3: «Reiniciar Explorer ahora» (junto al tweak «Menú contextual clásico de
// Windows 11»): lanza la acción del Centro de Rescate con confirmación y
// muestra el resultado en la propia tarjeta de Ajustes (AJUSTES.msgTweaks).
async function reiniciarExplorerAjustes(btn){
  if(SISTEMA.ocupadoRescate)return;
  if(!window.confirm(TR("mrc_reiniciar_explorer_c")))return;
  SISTEMA.ocupadoRescate="reiniciar_explorer";
  if(btn){ btn.disabled=true; btn.textContent=TR("reiniciando"); }
  try{
    const r=await api("/api/sistema/rescate",{accion:"reiniciar_explorer"});
    AJUSTES.msgTweaks=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
  }catch(err){
    AJUSTES.msgTweaks=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    SISTEMA.ocupadoRescate=null;
    if(TAB==="ajustes")renderTabs();
  }
}

// ---- v2.3: Tarjeta «Perfiles rápidos» (conjuntos reversibles de 1 clic) ----
// El catálogo CERRADO vive en el backend (PERFILES sobre TWEAKS): cada
// cambio se aplica vía toggle_tweak (respaldo automático) y «Restaurar
// valores originales» revierte el perfil desde dstforge_tweaks_backup.json.
async function cargarPerfiles(){
  if(AJUSTES.cargandoPerfiles)return; // ya hay una consulta en curso
  AJUSTES.cargandoPerfiles=true;
  try{
    AJUSTES.perfiles=await apiGet("/api/ajustes/perfiles",60000);
  }catch(err){
    AJUSTES.perfiles={ok:false,perfiles:[],error:String(err&&err.message?err.message:err)};
  }finally{
    AJUSTES.cargandoPerfiles=false;
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* el repintado no debe congelar */ }
  }
}
function renderAjustesPerfiles(){
  const t=document.createElement("section");
  t.className="tarjeta solo-avanzado"; t.id="ajustesPerfilesTarjeta";
  const cab=document.createElement("div"); cab.className="sistema-cab";
  const izq=document.createElement("div"); izq.className="sistema-cab-izq";
  const h2=document.createElement("h2"); h2.textContent=TR("perfiles_title");
  izq.appendChild(h2);
  const der=document.createElement("div"); der.className="sistema-cab-der";
  const bRest=document.createElement("button"); bRest.className="btn btn-mini";
  bRest.id="btnRestaurarTodosPerfiles";
  bRest.textContent=TR("restaurar_valores_originales");
  bRest.title=TR("devuelve_todos_los_ajustes_al_estado_exacto_ante");
  bRest.disabled=AJUSTES.ocupadoRestaurar||AJUSTES.ocupadoTweak!=null||AJUSTES.ocupadoPerfil!=null;
  // Enlace al restaurar ya existente (mismo flujo y confirmación que tweaks).
  bRest.addEventListener("click",()=>restaurarTweaks(bRest));
  der.appendChild(bRest);
  cab.appendChild(izq); cab.appendChild(der);
  t.appendChild(cab);
  const sub=document.createElement("div"); sub.className="subtitulo";
  sub.textContent=TR("perfiles_sub"); t.appendChild(sub);
  if(AJUSTES.msgPerfiles){
    const m=document.createElement("div");
    m.className="sistema-estado"+(AJUSTES.msgPerfiles.charAt(0)==="⚠"?" error":"");
    m.textContent=AJUSTES.msgPerfiles; t.appendChild(m);
  }
  const datos=AJUSTES.perfiles;
  if(AJUSTES.cargandoPerfiles&&!datos){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("perfiles_cargando"); t.appendChild(p);
    return t;
  }
  if(!datos||datos.ok===false){
    const p=document.createElement("div"); p.className="sistema-estado error";
    p.textContent=TR("perfiles_err")+((datos&&datos.error)||TR("error_desconocido"));
    t.appendChild(p); return t;
  }
  const grid=document.createElement("div"); grid.className="perfiles-grid";
  for(const perfil of datos.perfiles||[]){
    grid.appendChild(renderTarjetaPerfil(perfil));
  }
  t.appendChild(grid);
  const nota=document.createElement("div"); nota.className="sistema-aviso";
  nota.style.marginTop="10px";
  nota.textContent=TR("perfiles_reversibilidad");
  t.appendChild(nota);
  return t;
}
function renderTarjetaPerfil(perfil){
  const c=document.createElement("div"); c.className="perfil-card";
  const cabP=document.createElement("div"); cabP.className="perfil-cab";
  const nom=document.createElement("div"); nom.className="perfil-nombre";
  nom.textContent=TR(perfil.nombre_i18n||perfil.id);
  cabP.appendChild(nom);
  if(perfil.requieren_admin>0){
    const b=document.createElement("span"); b.className="badge badge-warn";
    b.textContent=TR("perfil_requiere_admin");
    b.title=TR("perfil_admin_tip");
    cabP.appendChild(b);
  }
  c.appendChild(cabP);
  const desc=document.createElement("div"); desc.className="perfil-desc";
  desc.textContent=TR(perfil.descripcion_i18n||"");
  c.appendChild(desc);
  const st=document.createElement("div"); st.className="perfil-estado";
  st.textContent=TR("perfil_ya_activos",{n:perfil.ya_activos||0,t:perfil.total||0});
  c.appendChild(st);
  const ul=document.createElement("div"); ul.className="perfil-ajustes";
  for(const a of perfil.ajustes||[]){
    const fila=document.createElement("div"); fila.className="perfil-fila";
    const cumplido=(a.activo_actual===!!a.activar);
    const marca=document.createElement("span");
    marca.className="perfil-marca"+(cumplido?" ok":"");
    marca.textContent=cumplido?"\u2713":"\u25cb";
    fila.appendChild(marca);
    const nomTw=document.createElement("span"); nomTw.className="perfil-tw";
    // Título traducido mediante TWEAK_I18N (espejo de renderAjustesTweaks).
    const tw=((AJUSTES.estado&&AJUSTES.estado.tweaks)||[]).find(x=>x&&x.id===a.id);
    nomTw.textContent=tweakTxt({id:a.id,titulo:(tw&&tw.titulo)||a.id},"titulo");
    nomTw.title=(a.activar?TR("activar"):TR("desactivar"))+
      (a.requiere_admin?" — "+TR("perfil_requiere_admin"):"");
    fila.appendChild(nomTw);
    ul.appendChild(fila);
  }
  c.appendChild(ul);
  const btn=document.createElement("button"); btn.className="btn btn-mini primario";
  btn.id="btnPerfil"+String(perfil.id);
  btn.textContent=AJUSTES.ocupadoPerfil===perfil.id?TR("perfil_aplicando"):TR("perfil_aplicar");
  btn.disabled=AJUSTES.ocupadoPerfil!=null||AJUSTES.ocupadoTweak!=null||AJUSTES.ocupadoRestaurar;
  btn.addEventListener("click",()=>aplicarPerfil(perfil.id));
  c.appendChild(btn);
  return c;
}
async function aplicarPerfil(id){
  if(AJUSTES.ocupadoPerfil||AJUSTES.ocupadoTweak||AJUSTES.ocupadoRestaurar)return;
  const p=((AJUSTES.perfiles&&AJUSTES.perfiles.perfiles)||[]).find(x=>x&&x.id===id);
  const nombre=p?TR(p.nombre_i18n||id):id;
  if(!window.confirm(TR("perfil_confirmar",{nombre,n:(p&&p.total)||"?"})))return;
  AJUSTES.ocupadoPerfil=id;
  try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* el repintado no debe congelar */ }
  try{
    const r=await api("/api/ajustes/perfiles/aplicar",{id});
    let msg=(r.ok?"\u2713 ":TR("k"))+TR("perfil_ok",{n:r.aplicados||0});
    const omit=(r.omitidos_admin)||[];
    if(omit.length)msg+=" "+TR("cfg_omitidos_admin",{lista:omit.join(", ")});
    const errs=(r.errores)||[];
    if(errs.length)msg+=" "+TR("cfg_errores")+errs.join("; ");
    AJUSTES.msgPerfiles=msg;
    // Refresco del estado real: tweaks y perfiles (perfiles=null dispara la
    // recarga diferida del render).
    AJUSTES.perfiles=null;
    await cargarAjustesEstado();
  }catch(err){
    AJUSTES.msgPerfiles=TR("k")+TR("perfil_err")+String(err&&err.message?err.message:err);
    AJUSTES.perfiles=null;
  }finally{
    AJUSTES.ocupadoPerfil=null;
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  }
}

// ---- v2.3: Tarjeta «Configuración y respaldo» (export/import .json) --------
// Export: GET /api/config/exportar (JSON versionado schema_version 1) →
// descarga dstforge_config.json. Import: selección de archivo + resumen con
// checkbox opcional de historial → POST /api/config/importar con flags.
async function exportarConfig(btn){
  if(btn){ btn.disabled=true; btn.textContent=TR("prog_exportando"); }
  try{
    const r=await fetch("/api/config/exportar");
    if(!r.ok){
      let mensaje="HTTP "+r.status;
      try{ const j=JSON.parse(await r.text()); if(j&&j.error)mensaje=j.error; }
      catch(e){ /* respuesta no JSON: se usa el mensaje genérico */ }
      throw new Error(mensaje);
    }
    const datos=await r.json();
    const blob=new Blob([JSON.stringify(datos,null,2)],{type:"application/json"});
    const nombre="dstforge_config.json";
    const a=document.createElement("a");
    if(typeof URL!=="undefined"&&URL.createObjectURL)a.href=URL.createObjectURL(blob);
    a.download=nombre;
    document.body.appendChild(a); a.click();
    if(a.remove)a.remove();
    if(typeof URL!=="undefined"&&URL.revokeObjectURL&&a.href){
      const href=a.href;
      setTimeout(()=>{ try{ URL.revokeObjectURL(href); }catch(e){} },2000);
    }
    AJUSTES.msgConfig="\u2713 "+TR("cfg_export_ok",{nombre});
  }catch(err){
    AJUSTES.msgConfig=TR("k")+TR("cfg_export_err")+String(err&&err.message?err.message:err);
  }finally{
    if(btn){ btn.disabled=false; btn.textContent=TR("cfg_exportar_btn"); }
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* el repintado no debe congelar */ }
  }
}
function renderAjustesConfig(){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="ajustesConfigTarjeta";
  const h2=document.createElement("h2"); h2.textContent=TR("cfg_title");
  t.appendChild(h2);
  const sub=document.createElement("div"); sub.className="subtitulo";
  sub.textContent=TR("cfg_sub"); t.appendChild(sub);
  if(AJUSTES.msgConfig){
    const m=document.createElement("div");
    m.className="sistema-estado"+(AJUSTES.msgConfig.charAt(0)==="⚠"?" error":"");
    m.textContent=AJUSTES.msgConfig; t.appendChild(m);
  }
  if(AJUSTES.importVista){ t.appendChild(renderPreviewImportacion()); return t; }
  const botones=document.createElement("div"); botones.className="barra-seleccion";
  botones.style.justifyContent="flex-start";
  const bExp=document.createElement("button"); bExp.className="btn btn-mini";
  bExp.id="btnExportarConfig"; bExp.textContent=TR("cfg_exportar_btn");
  bExp.disabled=AJUSTES.ocupadoImport;
  bExp.addEventListener("click",()=>exportarConfig(bExp));
  const bImp=document.createElement("button"); bImp.className="btn btn-mini";
  bImp.id="btnImportarConfig"; bImp.textContent=TR("cfg_importar_btn");
  bImp.disabled=AJUSTES.ocupadoImport;
  bImp.addEventListener("click",()=>seleccionarArchivoImportar());
  botones.appendChild(bExp); botones.appendChild(bImp);
  t.appendChild(botones);
  return t;
}
function seleccionarArchivoImportar(){
  const inp=document.createElement("input");
  inp.type="file"; inp.accept=".json";
  inp.id="importConfigArchivo";
  inp.style.display="none";
  inp.addEventListener("change",()=>leerArchivoImportar(inp));
  document.body.appendChild(inp);
  inp.click();
}
async function leerArchivoImportar(inp){
  const archivo=inp.files&&inp.files[0];
  if(inp.parentNode)inp.parentNode.removeChild(inp);
  if(!archivo)return;
  let datos;
  try{ datos=JSON.parse(await archivo.text()); }
  catch(e){
    AJUSTES.msgConfig=TR("k")+TR("cfg_import_invalid")+String(e&&e.message?e.message:e);
    try{ if(TAB==="ajustes")renderTabs(); }catch(e2){ /* idem */ }
    return;
  }
  // Validación estricta mínima en el cliente: el backend vuelve a validar.
  if(!datos||typeof datos!=="object"||Array.isArray(datos)||datos.schema_version!==1){
    AJUSTES.msgConfig=TR("k")+TR("cfg_import_invalid")+"schema_version 1";
    try{ if(TAB==="ajustes")renderTabs(); }catch(e2){ /* idem */ }
    return;
  }
  AJUSTES.importVista={datos,incluirHist:false};
  try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
}
function renderPreviewImportacion(){
  const v=AJUSTES.importVista;
  const wrap=document.createElement("div"); wrap.className="import-preview";
  const tit=document.createElement("div"); tit.className="import-preview-titulo";
  tit.textContent=TR("cfg_import_resumen"); wrap.appendChild(tit);
  const ul=document.createElement("div");
  const item=(s)=>{
    const d=document.createElement("div"); d.className="import-item";
    d.textContent="\u2022 "+s; ul.appendChild(d);
  };
  if(v.datos.ui_prefs&&typeof v.datos.ui_prefs==="object")item(TR("cfg_import_ui"));
  const tw=v.datos.tweaks&&typeof v.datos.tweaks==="object"&&!Array.isArray(v.datos.tweaks)
    ?Object.keys(v.datos.tweaks):[];
  if(tw.length)item(TRP("cfg_import_tw",tw.length,{n:tw.length}));
  const hist=Array.isArray(v.datos.historial)?v.datos.historial
    :(v.datos.historial&&typeof v.datos.historial==="object"?v.datos.historial:null);
  wrap.appendChild(ul);
  if(hist){
    // Checkbox OPCIONAL: el historial no se pisa sin querer (default del
    // backend: aplicar_historial=false).
    const lab=document.createElement("label"); lab.className="sel-todo";
    lab.style.marginTop="6px";
    const chk=document.createElement("input"); chk.type="checkbox";
    chk.className="chk-seguro"; chk.id="importIncluirHistorial";
    chk.checked=!!v.incluirHist;
    chk.addEventListener("change",()=>{ v.incluirHist=chk.checked; });
    lab.appendChild(chk);
    const txt=document.createElement("span");
    txt.textContent=TR("cfg_import_hist_chk",{n:Array.isArray(hist)?hist.length:0});
    lab.appendChild(txt);
    wrap.appendChild(lab);
  }
  const botones=document.createElement("div"); botones.className="barra-seleccion";
  botones.style.justifyContent="flex-start";
  const bOk=document.createElement("button"); bOk.className="btn btn-mini primario";
  bOk.id="btnImportarAplicar";
  bOk.textContent=AJUSTES.ocupadoImport?TR("aplicando"):TR("cfg_import_aplicar");
  bOk.disabled=AJUSTES.ocupadoImport;
  bOk.addEventListener("click",()=>aplicarImport());
  const bNo=document.createElement("button"); bNo.className="btn btn-mini";
  bNo.id="btnImportarDescartar"; bNo.textContent=TR("cfg_import_cancel");
  bNo.disabled=AJUSTES.ocupadoImport;
  bNo.addEventListener("click",()=>{
    AJUSTES.importVista=null;
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  });
  botones.appendChild(bOk); botones.appendChild(bNo);
  wrap.appendChild(botones);
  return wrap;
}
async function aplicarImport(){
  const v=AJUSTES.importVista;
  if(!v||AJUSTES.ocupadoImport)return;
  AJUSTES.ocupadoImport=true;
  try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* el repintado no debe congelar */ }
  try{
    const cuerpo=Object.assign({},v.datos,{
      aplicar_ui_prefs:true,
      aplicar_tweaks:true,
      aplicar_historial:!!v.incluirHist
    });
    const r=await api("/api/config/importar",cuerpo);
    let msg=(r.ok?"\u2713 ":TR("k"))+TR("cfg_import_done",{
      ui:r.ui_prefs_aplicado?TR("cfg_si"):TR("cfg_no"),
      tw:TRP("cfg_import_tw_aplicados",r.tweaks_aplicados||0,{n:r.tweaks_aplicados||0}),
      hist:r.historial_importado?TR("cfg_si"):TR("cfg_no")
    });
    const omit=(r.tweaks_omitidos_admin)||[];
    if(omit.length)msg+=" "+TR("cfg_omitidos_admin",{lista:omit.join(", ")});
    const errs=(r.errores)||[];
    if(errs.length)msg+=" "+TR("cfg_errores")+errs.join("; ");
    AJUSTES.msgConfig=msg;
    AJUSTES.importVista=null;
    // Sincroniza las preferencias locales y la UI viva (idioma, tema…).
    try{ await cargarPreferencias(); aplicarPreferenciasUI(); }catch(e){ /* cosmético */ }
    // Refresco del estado real: tweaks y perfiles.
    AJUSTES.perfiles=null;
    await cargarAjustesEstado();
  }catch(err){
    AJUSTES.msgConfig=TR("k")+String(err&&err.message?err.message:err);
    AJUSTES.importVista=null;
  }finally{
    AJUSTES.ocupadoImport=false;
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  }
}

// ---- v2.5: Tarjeta «Acerca de y actualizaciones» (comprobación MANUAL) -------
// El servidor consulta GitHub Releases SOLO cuando el usuario pulsa el botón
// (POST /api/app/comprobar_actualizacion: curl.exe con --max-time 10 y, si no
// existe, PowerShell Invoke-RestMethod con -TimeoutSec 12). NUNCA al arrancar
// ni en segundo plano: la promesa 100% offline por defecto se mantiene.
// «Abrir el Release» pasa por POST /api/app/abrir_release, que vuelve a
// validar la URL contra https://github.com/megatrondst/DSTForge/ antes de
// abrirla en el navegador predeterminado.
const VERSIONES={estado:null,ocupado:false,msgAbrir:null,actualizando:false,msgActualizar:null};
/// Versión de la app: se lee de /api/info (ya consultado al arrancar).
function versionActualApp(){
  const v=SISTEMA&&SISTEMA.info?SISTEMA.info.version:null;
  return (typeof v==="string"&&v)?v:null;
}
/// Formatea el `published_at` (RFC 3339) en el idioma activo; "" si no parsea.
function fmtPublicado(iso){
  if(!iso)return "";
  const d=new Date(iso);
  if(isNaN(d.getTime()))return "";
  try{ return d.toLocaleString(LOC_IDIOMA()); }catch(e){ return d.toLocaleString(); }
}
async function comprobarActualizaciones(btn){
  if(VERSIONES.ocupado||VERSIONES.actualizando)return;
  VERSIONES.ocupado=true; VERSIONES.msgAbrir=null; VERSIONES.msgActualizar=null;
  try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* el repintado no debe congelar */ }
  try{
    const r=await api("/api/app/comprobar_actualizacion",{});
    VERSIONES.estado=(r&&typeof r==="object")?r:{ok:false,error:TR("about_respuesta_inesperada")};
  }catch(err){
    VERSIONES.estado={ok:false,error:String(err&&err.message?err.message:err)};
  }finally{
    VERSIONES.ocupado=false;
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  }
}
async function abrirRelease(url){
  if(!url)return;
  VERSIONES.msgAbrir=null;
  try{
    const r=await api("/api/app/abrir_release",{url:url});
    if(!(r&&r.ok))VERSIONES.msgAbrir="\u26a0 "+TR("about_abrir_err")+((r&&r.error)||"");
  }catch(err){
    VERSIONES.msgAbrir="\u26a0 "+TR("about_abrir_err")+String(err&&err.message?err.message:err);
  }
  try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
}
async function aplicarActualizacion(estado){
  if(!estado||VERSIONES.actualizando)return;
  const ver=estado.version_nueva||estado.tag||"";
  const claveConfirm=estado.requiere_uac?"about_update_confirm_uac":"about_update_confirm";
  if(!confirm(TR(claveConfirm,{version:ver})))return;
  VERSIONES.actualizando=true; VERSIONES.msgActualizar=null;
  try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  try{
    const r=await api("/api/app/aplicar_actualizacion",{tag:estado.tag});
    if(r&&r.ok){
      VERSIONES.msgActualizar="\u2713 "+TR("about_restarting");
    }else{
      VERSIONES.actualizando=false;
      VERSIONES.msgActualizar="\u26a0 "+TR("about_update_err")+((r&&r.error)||TR("about_respuesta_inesperada"));
    }
  }catch(err){
    VERSIONES.actualizando=false;
    VERSIONES.msgActualizar="\u26a0 "+TR("about_update_err")+String(err&&err.message?err.message:err);
  }
  try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
}
function renderAjustesVersiones(){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="ajustesVersionesTarjeta";
  const h2=document.createElement("h2"); h2.textContent=TR("about_title");
  t.appendChild(h2);
  const sub=document.createElement("div"); sub.className="subtitulo";
  sub.textContent=TR("about_sub"); t.appendChild(sub);

  // Versión instalada (local: no requiere red).
  const filaVer=document.createElement("div"); filaVer.className="sistema-cab";
  const lbl=document.createElement("div"); lbl.className="subtitulo";
  lbl.textContent=TR("about_version_lbl")+": ";
  const val=document.createElement("strong");
  val.textContent="v"+(versionActualApp()||"\u2014");
  filaVer.appendChild(lbl); filaVer.appendChild(val);
  t.appendChild(filaVer);
  if(!(SISTEMA&&SISTEMA.info&&SISTEMA.info.version)){
    // Sin /api/info aún: se pide una vez y se repinta (local, sin Internet).
    (async()=>{
      try{ SISTEMA.info=await apiGet("/api/info",8000); }
      catch(e){ /* se queda el guion largo */ }
      try{ if(TAB==="ajustes")renderTabs(); }catch(e2){ /* idem */ }
    })();
  }

  // Nota explícita de que NUNCA hay conexión automática.
  const nota=document.createElement("div"); nota.className="sistema-estado";
  nota.textContent=TR("about_offline_note"); t.appendChild(nota);

  const estado=VERSIONES.estado;
  if(estado){
    const caja=document.createElement("div");
    let texto,esError=false;
    if(estado.ok&&estado.hay_nueva){
      texto=TR("about_nueva",{version:estado.version_nueva||estado.tag||""});
      const fecha=fmtPublicado(estado.publicado_en||"");
      if(fecha)texto+=" — "+TR("about_nueva_publicada",{fecha});
    }else if(estado.ok){
      texto="\u2713 "+TR("about_al_dia");
    }else{
      texto="\u26a0 "+TR("about_error")+String(estado.error||"");
      esError=true;
    }
    caja.className="sistema-estado"+(esError?" error":"");
    caja.textContent=texto; t.appendChild(caja);
    // Notas sanitizadas de la release (solo texto plano vía textContent).
    if(estado.ok&&estado.hay_nueva&&estado.notas){
      const lblNotas=document.createElement("div"); lblNotas.className="subtitulo";
      lblNotas.textContent=TR("about_notas_lbl");
      t.appendChild(lblNotas);
      const cajaNotas=document.createElement("div"); cajaNotas.className="sistema-estado";
      cajaNotas.style.whiteSpace="pre-wrap";
      cajaNotas.style.maxHeight="180px";
      cajaNotas.style.overflow="auto";
      cajaNotas.textContent=String(estado.notas);
      t.appendChild(cajaNotas);
    }
    if(estado.ok&&estado.hay_nueva&&!estado.puede_actualizar_directo){
      const avisoSha=document.createElement("div"); avisoSha.className="subtitulo";
      avisoSha.textContent=TR("about_sin_sha256");
      t.appendChild(avisoSha);
    }
    // Botones de acción de la release: actualización directa SHA-256 + abrir en navegador.
    if(estado.ok&&((estado.hay_nueva&&estado.puede_actualizar_directo)||estado.url)){
      const botones=document.createElement("div"); botones.className="barra-seleccion";
      botones.style.justifyContent="flex-start";
      if(estado.hay_nueva&&estado.puede_actualizar_directo){
        const bAct=document.createElement("button"); bAct.className="btn btn-mini primario";
        bAct.id="btnAplicarActualizacion";
        bAct.textContent=VERSIONES.actualizando
          ? TR("about_updating")
          : TR("about_update_btn",{version:estado.version_nueva||estado.tag||""});
        bAct.disabled=VERSIONES.actualizando;
        bAct.addEventListener("click",()=>aplicarActualizacion(estado));
        botones.appendChild(bAct);
      }
      if(estado.url){
        const bAbrir=document.createElement("button"); bAbrir.className="btn btn-mini";
        bAbrir.id="btnAbrirRelease"; bAbrir.textContent=TR("about_abrir");
        bAbrir.addEventListener("click",()=>abrirRelease(estado.url));
        botones.appendChild(bAbrir);
      }
      t.appendChild(botones);
    }
  }
  if(VERSIONES.msgActualizar){
    const ma=document.createElement("div");
    ma.className="sistema-estado"+(VERSIONES.msgActualizar.charAt(0)==="\u26a0"?" error":"");
    ma.textContent=VERSIONES.msgActualizar; t.appendChild(ma);
  }
  if(VERSIONES.msgAbrir){
    const m=document.createElement("div");
    m.className="sistema-estado"+(VERSIONES.msgAbrir.charAt(0)==="⚠"?" error":"");
    m.textContent=VERSIONES.msgAbrir; t.appendChild(m);
  }

  const botones=document.createElement("div"); botones.className="barra-seleccion";
  botones.style.justifyContent="flex-start";
  const bCheck=document.createElement("button"); bCheck.className="btn btn-mini primario";
  bCheck.id="btnComprobarActualizaciones";
  bCheck.textContent=VERSIONES.ocupado?TR("about_checking"):TR("about_check_btn");
  bCheck.disabled=VERSIONES.ocupado||VERSIONES.actualizando;
  bCheck.addEventListener("click",()=>comprobarActualizaciones(bCheck));
  botones.appendChild(bCheck);
  t.appendChild(botones);
  return t;
}

// ---- Tarjeta 3b: Limpiador opcional de bloatware (v1.7.0) ------------------
// Catálogo CERRADO en el backend (src-tauri/src/ajustes.rs, BLOATWARE_APPX): «Comprobar
// instaladas» lanza UNA sola llamada PowerShell (Get-AppxPackage) y «Quitar»
// desinstala UNA app con confirmación previa (se puede reinstalar desde la
// Microsoft Store). Nunca se toca nada fuera del catálogo: el backend
// devuelve 400 para ids ajenos (Edge WebView2, Microsoft Store, Seguridad de
// Windows y Calculadora están fuera por diseño).
const NOMBRES_BLOAT={
  "Microsoft.Copilot":"Copilot",
  "Microsoft.BingNews":"Bing News",
  "Microsoft.BingWeather":"Bing Weather",
  "Microsoft.Getstarted":"Get Started",
  "Microsoft.MicrosoftSolitaireCollection":"Microsoft Solitaire Collection",
  "Clipchamp.Clipchamp":"Clipchamp",
  "Microsoft.People":"People",
  "Microsoft.Todos":"Microsoft To Do"};
const BLOAT_I18N={"Microsoft.BingWeather":"bing_weather_clima","Microsoft.Getstarted":"get_started_consejos","Microsoft.People":"people_contactos"};
function bloatNombre(id){const k=BLOAT_I18N[id];if(k)return TR(k);return NOMBRES_BLOAT[id]||id;}
async function cargarBloatware(){
  if(BLOAT.cargando)return; // ya hay una consulta en curso
  BLOAT.cargando=true; BLOAT.msg=null; BLOAT.msgStore=null;
  try{
    BLOAT.data=await apiGet("/api/ajustes/bloatware",90000);
  }catch(err){
    BLOAT.data={ok:false,apps:[],
                error:String(err&&err.message?err.message:err)};
  }finally{
    BLOAT.cargando=false;
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* el repintado no debe congelar */ }
  }
}
function renderAjustesBloatware(){
  const t=document.createElement("section");
  t.className="tarjeta solo-avanzado"; t.id="ajustesBloatwareTarjeta";
  const cab=document.createElement("div"); cab.className="sistema-cab";
  const izq=document.createElement("div"); izq.className="sistema-cab-izq";
  const h2=document.createElement("h2");
  h2.textContent=TR("bloat_title");
  izq.appendChild(h2);
  const der=document.createElement("div"); der.className="sistema-cab-der";
  const bCheck=document.createElement("button"); bCheck.className="btn btn-mini";
  bCheck.id="btnComprobarBloatware";
  bCheck.textContent=BLOAT.cargando?TR("comprobando"):TR("comprobar_instaladas");
  bCheck.disabled=BLOAT.cargando||BLOAT.quitando!=null;
  bCheck.addEventListener("click",()=>cargarBloatware());
  der.appendChild(bCheck);
  cab.appendChild(izq); cab.appendChild(der);
  t.appendChild(cab);
  const sub=document.createElement("div"); sub.className="subtitulo";
  sub.textContent=TR("solo_apps_opcionales_de_un_catalogo_cerrado_copi");
  t.appendChild(sub);
  if(BLOAT.msg){
    const m=document.createElement("div");
    m.className="sistema-estado"+(BLOAT.msg.charAt(0)==="⚠"?" error":"");
    m.textContent=BLOAT.msg; t.appendChild(m);
  }
  if(BLOAT.msgStore){
    // v2.0.x: la reinstalación automática falló (o la app está retirada de la
    // Store): se ofrece la ficha oficial «ms-windows-store://» como plan B.
    const d=document.createElement("div"); d.className="sistema-aviso";
    d.textContent=TR("store_ficha_pref");
    const a=document.createElement("a"); a.href=BLOAT.msgStore;
    a.textContent=TR("abrir_ficha_oficial"); a.rel="noopener";
    d.appendChild(a); t.appendChild(d);
  }
  if(BLOAT.cargando&&!BLOAT.data){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("store_consultando_appx"); t.appendChild(p);
    return t;
  }
  if(!BLOAT.data){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("pulsa_comprobar_instaladas_para_ver_que_apps_del");
    t.appendChild(p); return t;
  }
  if(BLOAT.data.ok===false){
    const p=document.createElement("div"); p.className="sistema-estado error";
    p.textContent=TR("no_se_pudo_comprobar_las_apps_instaladas")+
      (BLOAT.data.error||TR("error_desconocido"));
    t.appendChild(p); return t;
  }
  const apps=BLOAT.data.apps||[];
  const instaladas=new Set(apps.map(a=>a.id));
  // v2.0.x: el catálogo ahora llega como ARRAY DE OBJETOS
  // {id, nombre, icono, store_id} (fuente de verdad del backend: nombre
  // legible, icono SVG real y ficha oficial de la Store). El mapa
  // NOMBRES_BLOAT queda solo como respaldo si el backend no manda catálogo.
  // El backend ya lo sirve ORDENADO con el comparador natural; aquí se
  // aplica además como doble seguridad (misma regla: letras A–Z, dígitos al
  // final) para el respaldo local y para cualquier catálogo sin ordenar.
  const catalogo=((Array.isArray(BLOAT.data.catalogo)&&BLOAT.data.catalogo.length)
    ?BLOAT.data.catalogo
    :Object.keys(NOMBRES_BLOAT).map(id=>({id:id,nombre:bloatNombre(id),icono:id+".svg",store_id:null})))
    .slice()
    .sort((a,b)=>ordenNaturalNombres(a&&a.nombre,b&&b.nombre));
  // v1.7.x: cuadrícula de mosaicos visuales (estilo Menú Inicio de Windows 11,
  // igual que «Instalar apps recomendadas»): emblema SVG en color característico,
  // nombre centrado y badge «Instalada» / «No instalada». Las instaladas llevan
  // el botón «Quitar» y las NO instaladas llevan «Reinstalar» (v2.0.x: winget
  // → Add-AppxPackage → ficha de Store como último recurso).
  const ocupado=BLOAT.quitando!=null||BLOAT.reinstalando!=null;
  const grid=document.createElement("div");
  grid.className="rec-grid bloat-grid"; grid.id="bloatGrid";
  grid.innerHTML=catalogo.map(app=>{
    const id=app.id;
    const nombre=app.nombre||bloatNombre(id);
    const instalada=instaladas.has(id);
    const info=apps.find(a=>a.id===id);
    const icono=app.icono||(id+".svg");
    const reinstalando=BLOAT.reinstalando===id;
    return '<div class="bloat-tile'+(instalada?"":" no-instalada")+'" data-bloat-id="'+esc(id)+'" title="'+
      esc(nombre+(info&&info.version?(TR("version")+info.version):"")+" · paquete "+id)+'">'+
      '<span class="rec-tile-ico">'+mosaicoSvg(id,nombre)+
        '<img class="rec-tile-img" src="/static/icons/'+esc(icono)+'" alt="'+esc(nombre)+
        '" width="36" height="36"></span>'+
      '<span class="rec-tile-nom">'+esc(nombre)+"</span>"+
      (instalada
        ?'<span class="badge badge-ok">'+esc(TR("instalada"))+'</span>'+
         '<button type="button" class="btn btn-mini bloat-quitar"'+(ocupado?" disabled":"")+
         ' title="'+esc(TR("store_desinstala_pref"))+esc(nombre)+TR("bloat_quitar_tail")
        :'<span class="badge badge-muted">'+esc(TR("no_instalada"))+'</span>'+
         '<button type="button" class="btn btn-mini bloat-reinstalar"'+((ocupado&&!reinstalando)?" disabled":"")+'>'+
         (reinstalando?TR("reinstalando"):TR("reinstalar"))+"</button>")+
      "</div>";
  }).join("");
  t.appendChild(grid);
  // Delegación: el botón «Quitar» desinstala UNA app y «Reinstalar» (v2.0.x)
  // la reinstala por winget/Add-AppxPackage, ambas con confirmación previa y
  // sin repintar toda la tarjeta.
  grid.addEventListener("click",ev=>{
    const bq=ev.target.closest("button.bloat-quitar");
    if(bq&&!bq.disabled){
      const tile=bq.closest(".bloat-tile");
      if(tile&&tile.dataset.bloatId)quitarBloatware(tile.dataset.bloatId,bq);
      return;
    }
    const br=ev.target.closest("button.bloat-reinstalar");
    if(!br||br.disabled)return;
    const tile=br.closest(".bloat-tile");
    if(tile&&tile.dataset.bloatId)reinstalarBloatware(tile.dataset.bloatId,br);
  });
  return t;
}
async function quitarBloatware(id,btn){
  if(BLOAT.quitando||BLOAT.reinstalando)return;
  const nombre=bloatNombre(id);
  if(!window.confirm(TR("desinstalar_quote")+nombre+TR("close_paren_pfx")+id+TR("bloat_confirm_tail")+
      TR("puedes_reinstalarla_en_cualquier_momento_con_rei")+
      TR("continuar")))return;
  BLOAT.quitando=id;
  if(btn){ btn.disabled=true; btn.textContent=TR("prog_quitando"); }
  try{
    const r=await api("/api/ajustes/bloatware/quitar",{id});
    BLOAT.msg=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
    if(r.ok)BLOAT.data=null; // la lista queda obsoleta: volver a comprobar
  }catch(err){
    BLOAT.msg=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    BLOAT.quitando=null;
    if(TAB==="ajustes")renderTabs();
  }
}
// v2.0.x: «Reinstalar» en tiles «No instalada» — cadena del backend:
// winget install → Add-AppxPackage -Register → ficha oficial de la Store
// (fallback_store_url «ms-windows-store://»). Al terminar, la lista de
// instaladas se refresco sola (auto-refresh con cargarBloatware).
async function reinstalarBloatware(id,btn){
  if(BLOAT.reinstalando||BLOAT.quitando)return;
  const entrada=(BLOAT.data&&Array.isArray(BLOAT.data.catalogo))
    ?BLOAT.data.catalogo.find(a=>a&&a.id===id):null;
  const nombre=(entrada&&entrada.nombre)||bloatNombre(id);
  if(!window.confirm(TR("reinstalar_quote")+nombre+TR("ejecucion_silenciosa_winget_registro_appx_ficha")))return;
  BLOAT.reinstalando=id; BLOAT.msg=null; BLOAT.msgStore=null;
  if(btn){ btn.disabled=true; btn.textContent=TR("reinstalando"); }
  try{
    const r=await api("/api/ajustes/bloatware/reinstalar",{id});
    BLOAT.msg=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
    // Ficha oficial de Store como plan B cuando winget/AppX no lograron
    // reinstalar (o la app está retirada de la Store).
    if(!r.ok&&r.fallback_store_url)BLOAT.msgStore=r.fallback_store_url;
    if(r.ok){ BLOAT.data=null; cargarBloatware(); } // auto-refresh del estado real
  }catch(err){
    BLOAT.msg=TR("k")+(err&&err.message?err.message:String(err));
    // El endpoint devuelve 500 con fallback_store_url en el cuerpo cuando la
    // reinstalación automática falla: se conserva el enlace oficial.
    if(err&&err.datos&&err.datos.fallback_store_url)BLOAT.msgStore=err.datos.fallback_store_url;
  }finally{
    BLOAT.reinstalando=null;
    if(TAB==="ajustes")renderTabs();
  }
}

// ---- Tarjeta 4: Datos y respaldos (v1.1; v1.6.0: visor de registro y
// «Deshacer todo») -------------------------------------------------------------
// Carpeta de datos activa (modo portable/AppData), apertura en el Explorador,
// exportación de respaldos a un .zip, visor compacto del registro de cambios
// (GET /api/datos/log) y deshacer global de todo lo que tocó DSTForge
// (POST /api/datos/deshacer_todo, con confirmación explícita).
// GET /api/datos/exportar_respaldos responde 404 con JSON claro cuando aún no
// hay respaldos: se muestra como aviso discreto, nunca como error de red.
const DATOS={info:null,cargando:false,msg:null,
             log:null,cargandoLog:false,logAbierto:false,deshaciendo:false};
async function cargarDatosInfo(){
  if(DATOS.cargando)return; // ya hay una consulta en curso
  DATOS.cargando=true;
  try{
    DATOS.info=await apiGet("/api/datos/info",15000);
  }catch(err){
    DATOS.info={ok:false,error:String(err&&err.message?err.message:err)};
  }finally{
    DATOS.cargando=false;
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* el repintado no debe congelar */ }
  }
}
function renderAjustesDatos(){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="ajustesDatosTarjeta";
  const h2=document.createElement("h2"); h2.textContent=TR("datos_respaldos");
  t.appendChild(h2);
  if(DATOS.msg){
    const m=document.createElement("div");
    m.className="sistema-estado"+(DATOS.msg.charAt(0)==="⚠"?" error":"");
    m.textContent=DATOS.msg; t.appendChild(m);
  }
  const info=DATOS.info;
  if(DATOS.cargando&&!info){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("consultando_la_carpeta_de_datos"); t.appendChild(p);
    return t;
  }
  if(!info||info.ok===false){
    const p=document.createElement("div"); p.className="sistema-estado error";
    p.textContent=TR("no_se_pudo_leer_la_carpeta_de_datos")+
      ((info&&info.error)||TR("error_desconocido"));
    t.appendChild(p); return t;
  }
  const sub=document.createElement("div"); sub.className="subtitulo";
  sub.textContent=TR("log_historial_y_respaldos_de_dstforge_se_guardan_e");
  t.appendChild(sub);
  const fila=document.createElement("div"); fila.className="barra-seleccion alm-ctrl";
  const rutaInp=document.createElement("input"); rutaInp.className="ruta-input";
  rutaInp.id="datosRutaInput"; rutaInp.readOnly=true;
  rutaInp.value=String(info.ruta||"");
  fila.appendChild(rutaInp);
  const portable=info.modo==="portable";
  const badge=document.createElement("span");
  badge.id="datosBadgeModo";
  badge.className="badge "+(portable?"portable":"appdata");
  badge.textContent=portable?"Portable":"AppData";
  badge.title=portable
    ?TR("modo_portable_los_datos_viven_junto_al_ejecutabl")
    :TR("modo_appdata_los_datos_viven_en_localappdata_sys");
  fila.appendChild(badge);
  t.appendChild(fila);
  if(Array.isArray(info.archivos)&&info.archivos.length){
    const arch=document.createElement("div"); arch.className="subtitulo";
    arch.style.marginTop="8px";
    arch.textContent=TR("archivos_detectados")+info.archivos.join(" · ");
    t.appendChild(arch);
  }
  const botones=document.createElement("div"); botones.className="barra-seleccion";
  botones.style.justifyContent="flex-start";
  const bAbrir=document.createElement("button"); bAbrir.className="btn btn-mini";
  bAbrir.id="btnAbrirDatos"; bAbrir.textContent=TR("abrir_carpeta_de_datos");
  bAbrir.addEventListener("click",()=>abrirCarpetaDatos(bAbrir));
  const bExp=document.createElement("button"); bExp.className="btn btn-mini";
  bExp.id="btnExportarRespaldos"; bExp.textContent=TR("exportar_respaldos");
  bExp.addEventListener("click",()=>exportarRespaldos(bExp));
  // v1.7.0: respaldo post-formateo de la configuración de IA local (solo
  // configs JSON/MD, nunca modelos): .zip ligero + README de reinstalación.
  const bIa=document.createElement("button");
  bIa.className="btn btn-mini solo-avanzado";
  bIa.id="btnExportarEntornoIA";
  bIa.textContent=TR("ia_respaldar_config_btn");
  bIa.title=TR("zip_ligero_con_las_configs_json_md_de_opencode_y")
    +TR("nunca_modelos_gguf_readme_con_los_comandos_para");
  bIa.addEventListener("click",()=>exportarEntornoIA(bIa));
  const bLog=document.createElement("button"); bLog.className="btn btn-mini";
  bLog.id="btnVerRegistro"; bLog.textContent=DATOS.logAbierto?TR("ocultar_registro_de_cambios"):TR("ver_registro_de_cambios");
  bLog.addEventListener("click",()=>verRegistroCambios());
  const bDeshacer=document.createElement("button"); bDeshacer.className="btn btn-mini peligro";
  bDeshacer.id="btnDeshacerTodo";
  bDeshacer.textContent=DATOS.deshaciendo?TR("deshaciendo"):TR("deshacer_todo_lo_que_toco_dstforge");
  bDeshacer.disabled=!!DATOS.deshaciendo;
  bDeshacer.addEventListener("click",()=>deshacerTodoDstForge());
  botones.appendChild(bAbrir); botones.appendChild(bExp);
  botones.appendChild(bIa);
  botones.appendChild(bLog); botones.appendChild(bDeshacer);
  t.appendChild(botones);
  if(DATOS.logAbierto)t.appendChild(renderVisorRegistro());
  return t;
}
async function abrirCarpetaDatos(btn){
  if(btn)btn.disabled=true;
  try{
    await api("/api/datos/abrir_carpeta",{});
    DATOS.msg=TR("carpeta_de_datos_abierta_en_el_explorador");
  }catch(err){
    DATOS.msg=TR("no_se_pudo_abrir_la_carpeta")+(err&&err.message?err.message:err);
  }finally{
    if(btn)btn.disabled=false;
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  }
}
async function exportarRespaldos(btn){
  if(btn){ btn.disabled=true; btn.textContent=TR("prog_exportando"); }
  try{
    const r=await fetch("/api/datos/exportar_respaldos");
    if(!r.ok){
      let mensaje=TR("no_se_pudieron_exportar_los_respaldos_http")+r.status+")";
      try{ const j=JSON.parse(await r.text()); if(j&&j.error)mensaje=j.error; }
      catch(e){ /* respuesta no JSON: se usa el mensaje genérico */ }
      throw new Error(mensaje);
    }
    const blob=await r.blob();
    let nombre="dstforge_respaldos.zip";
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
    DATOS.msg="\u2713 "+TR("respaldos_exportados")+nombre+").";
  }catch(err){
    DATOS.msg=TR("k")+(err&&err.message?err.message:err);
  }finally{
    if(btn){ btn.disabled=false; btn.textContent=TR("exportar_respaldos"); }
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  }
}
// v1.7.0: respaldo post-formateo de la configuración de IA local (OpenCode,
// presets y lanzadores de Strata). GET /api/datos/exportar_entorno_ia responde
// application/zip con SOLO configs JSON/MD (nunca modelos .gguf) + un
// README_RESTAURAR.txt; si no hay nada que respaldar devuelve 404 con JSON
// claro y se muestra como aviso discreto (mismo patrón que exportarRespaldos).
async function exportarEntornoIA(btn){
  if(btn){ btn.disabled=true; btn.textContent=TR("prog_respaldando"); }
  try{
    const r=await fetch("/api/datos/exportar_entorno_ia");
    if(!r.ok){
      let mensaje=TR("no_se_pudo_respaldar_la_config_de_ia_http")+r.status+")";
      try{ const j=JSON.parse(await r.text()); if(j&&j.error)mensaje=j.error; }
      catch(e){ /* respuesta no JSON: se usa el mensaje genérico */ }
      throw new Error(mensaje);
    }
    const blob=await r.blob();
    let nombre="dstforge_entorno_ia.zip";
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
    DATOS.msg="\u2713 "+TR("config_ia_respaldada")+" ("+nombre+").";
  }catch(err){
    DATOS.msg=TR("k")+(err&&err.message?err.message:err);
  }finally{
    if(btn){ btn.disabled=false; btn.textContent=TR("ia_respaldar_config_btn"); }
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  }
}
// v1.6.0: visor compacto del registro de cambios (últimas 200 líneas de
// dstforge_log.txt de la carpeta de datos activa) + «Abrir carpeta en AppData».
async function verRegistroCambios(){
  DATOS.logAbierto=!DATOS.logAbierto;
  try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  if(!DATOS.logAbierto||DATOS.log||DATOS.cargandoLog)return; // ya pedido o cerrado
  DATOS.cargandoLog=true;
  try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  try{
    DATOS.log=await apiGet("/api/datos/log",15000);
    if(DATOS.log&&DATOS.log.ok===false)throw new Error(DATOS.log.error||TR("error_del_servidor"));
  }catch(err){
    DATOS.log={ok:false,error:String(err&&err.message?err.message:err)};
  }finally{
    DATOS.cargandoLog=false;
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  }
}
function renderVisorRegistro(){
  const wrap=document.createElement("div");
  wrap.className="datos-log-visor"; wrap.id="datosLogVisor";
  const cab=document.createElement("div"); cab.className="datos-log-cab";
  const tit=document.createElement("div"); tit.className="datos-log-titulo";
  tit.textContent=TR("log_titulo");
  cab.appendChild(tit);
  const bCerrar=document.createElement("button"); bCerrar.className="btn btn-mini";
  bCerrar.id="btnCerrarRegistro"; bCerrar.textContent=TR("cerrar");
  bCerrar.addEventListener("click",()=>verRegistroCambios());
  cab.appendChild(bCerrar);
  wrap.appendChild(cab);
  if(DATOS.cargandoLog){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("cargando_registro"); wrap.appendChild(p); return wrap;
  }
  if(!DATOS.log||DATOS.log.ok===false){
    const p=document.createElement("div"); p.className="sistema-estado error";
    p.textContent=TR("no_se_pudo_leer_el_registro")+
      ((DATOS.log&&DATOS.log.error)||TR("error_desconocido"));
    wrap.appendChild(p); return wrap;
  }
  if(!DATOS.log.existe){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("todavia_no_hay_registro_de_cambios_dstforge_aun_no");
    wrap.appendChild(p); return wrap;
  }
  const fila=document.createElement("div"); fila.className="datos-log-ruta";
  const inp=document.createElement("input"); inp.className="ruta-input";
  inp.id="datosLogRutaInput"; inp.readOnly=true;
  inp.value=String(DATOS.log.ruta||"");
  fila.appendChild(inp);
  const bAbrirApp=document.createElement("button"); bAbrirApp.className="btn btn-mini";
  bAbrirApp.id="btnLogAbrirAppData"; bAbrirApp.textContent=TR("abrir_carpeta_en_appdata");
  bAbrirApp.addEventListener("click",()=>abrirCarpetaDatos(bAbrirApp));
  fila.appendChild(bAbrirApp);
  const bCopiar=document.createElement("button"); bCopiar.className="btn btn-mini";
  bCopiar.id="btnLogCopiar"; bCopiar.textContent=TR("copiar_registro");
  bCopiar.addEventListener("click",()=>copiarRegistro(bCopiar));
  fila.appendChild(bCopiar);
  wrap.appendChild(fila);
  const pre=document.createElement("pre"); pre.className="datos-log-lineas";
  pre.id="datosLogLineas";
  const lineas=Array.isArray(DATOS.log.lineas)?DATOS.log.lineas:[];
  pre.textContent=lineas.length?lineas.join("\n"):TR("registro_vacio");
  wrap.appendChild(pre);
  return wrap;
}
// Copia el registro completo al portapapeles: clipboard API con fallback
// textarea+execCommand (contextos no seguros / sin permiso). Feedback breve.
async function copiarRegistro(btn){
  const lineas=(DATOS.log&&Array.isArray(DATOS.log.lineas))?DATOS.log.lineas:[];
  const texto=lineas.join("\n");
  let ok=false;
  try{ await navigator.clipboard.writeText(texto); ok=true; }
  catch(e){
    try{
      const ta=document.createElement("textarea");
      ta.value=texto; ta.style.position="fixed"; ta.style.top="0"; ta.style.opacity="0";
      document.body.appendChild(ta); ta.select();
      ok=document.execCommand("copy"); ta.remove();
    }catch(e2){ ok=false; }
  }
  btn.textContent=ok?TR("copiado"):TR("error_al_copiar_el_registro");
  setTimeout(()=>{ try{ if(btn.isConnected)btn.textContent=TR("copiar_registro"); }catch(e){ /* idem */ } },1400);
}
// v1.6.0: deshacer de un clic todo lo que DSTForge ha tocado (tweaks
// respaldados + entradas de inicio deshabilitadas), con confirmación explícita.
async function deshacerTodoDstForge(){
  if(DATOS.deshaciendo)return;
  if(!window.confirm(TR("se_restauraran_los_valores_originales_de_todos_l_2")))return;
  DATOS.deshaciendo=true;
  try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  try{
    const r=await api("/api/datos/deshacer_todo",{});
    DATOS.msg=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
    await cargarDatosInfo();
  }catch(err){
    DATOS.msg=TR("k")+(err&&err.message?err.message:err);
  }finally{
    DATOS.deshaciendo=false;
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  }
}
