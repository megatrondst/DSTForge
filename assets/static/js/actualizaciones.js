"use strict";
// DSTForge — pestaña Actualizaciones (winget, apps recomendadas y auditor de drivers/firmware).
// ---- Pestaña «Actualizaciones» (winget) --------------------------------------
// Independiente del escaneo: se puede usar sin haber escaneado discos.
// Estado persistente: sobrevive a los re-renderizados parciales (buscador,
// toggle de versiones desconocidas, polling de la cola) sin repetir peticiones.
const ACTUALIZACIONES={lista:null,cargando:false,filtro:"",mostrarDesconocidas:false,sel:new Set(),estado:null,winget:null,msg:null,pollTimer:null};
function actColaActiva(){ return !!(ACTUALIZACIONES.estado&&ACTUALIZACIONES.estado.activo); }
// Datos visibles tras el filtro de búsqueda y el toggle de versiones
// desconocidas («Unknown»/«Desconocida»: winget no conoce su versión).
function actDatosVisibles(){
  const act=ACTUALIZACIONES;
  const f=(act.filtro||"").trim().toLowerCase();
  return (act.lista||[]).filter(p=>{
    if(!act.mostrarDesconocidas&&p.version_desconocida)return false;
    if(!f)return true;
    return String(p.nombre||"").toLowerCase().includes(f)||String(p.id||"").toLowerCase().includes(f);
  });
}
function actContador(){
  const act=ACTUALIZACIONES;
  if(act.winget===false)return TR("winget_no_disponible");
  if(act.cargando)return TR("consultando_winget");
  if(!act.lista)return TR("sin_buscar_todavia");
  const total=act.lista.length;
  const vis=actDatosVisibles().length;
  if(!total)return TR("todo_actualizado");
  // Contador sin redundancia con el título «Actualizaciones disponibles».
  let txt=(total===1?TR("act_1_disponible"):total+TRP("act_disponibles",total));
  if(vis!==total)txt+=TR("act_mostrando")+vis;
  return txt;
}
// Fila de la tabla: checkbox por fila + botón «Actualizar» individual. El
// botón (y su checkbox) se deshabilitan si hay cola activa o si el ID viene
// truncado con «…» (un ID truncado rompería el comando winget).
function actFilaHtml(p){
  const act=ACTUALIZACIONES;
  const truncado=!!p.id_truncado;
  const sel=act.sel.has(p.id);
  const cola=actColaActiva();
  const bloqueado=cola||truncado;
  const tituloTrunc=TR("el_id_viene_truncado_en_la_tabla_de_winget_no_se");
  const tituloChk=truncado?tituloTrunc:(cola?TR("ya_hay_una_cola_de_actualizacion_en_ejecucion"):TR("seleccionar_para_actualizar"));
  const tituloBtn=truncado?tituloTrunc:(cola?TR("ya_hay_una_cola_de_actualizacion_en_ejecucion"):TR("actualizar_quote")+p.nombre+TR("a_la_version")+p.version_disponible);
  return "<tr>"+
    '<td class="td-act-check"><input type="checkbox" class="chk-act" data-act-id="'+esc(p.id)+'"'+(sel?" checked":"")+(bloqueado?" disabled":"")+' title="'+esc(tituloChk)+'"></td>'+
    '<td class="td-programa">'+esc(p.nombre)+"</td>"+
    '<td class="td-act-id">'+esc(p.id)+(truncado?' <span class="badge badge-warn" title="'+esc(tituloTrunc)+'">' + TR("act_truncated") + '</span>':"")+"</td>"+
    "<td>"+esc(p.version_actual)+"</td>"+
    "<td>"+esc(p.version_disponible)+"</td>"+
    "<td>"+esc(p.origen)+"</td>"+
    '<td class="td-accion"><button class="btn btn-mini" data-act-actualizar="'+esc(p.id)+'"'+(bloqueado?" disabled":"")+' title="'+esc(tituloBtn)+'">'+(truncado?TR("act_truncated_id"):TR("act_update_btn"))+"</button></td>"+
    "</tr>";
}
// Repinta SOLO el <tbody>, el contador y los botones (el buscador conserva el
// foco mientras se escribe; mismo patrón que actualizarTbodyInicio).
function actActualizarTbody(){
  const act=ACTUALIZACIONES;
  const tbody=$("actTbody"); if(!tbody)return;
  const vis=actDatosVisibles();
  if(act.cargando){
    tbody.innerHTML='<tr><td colspan="7" class="td-vacio">' + TR("act_winget_loading") + '</td></tr>';
  }else if(act.winget===false){
    tbody.innerHTML='<tr><td colspan="7" class="td-vacio">' + TR("winget_missing") + '</td></tr>';
  }else if(!vis.length){
    let vacio;
    if(!act.lista)vacio=TR("act_no_list");
    else if(!act.lista.length)vacio=TR("act_all_up_to_date");
    else vacio=TR("act_no_match");
    tbody.innerHTML='<tr><td colspan="7" class="td-vacio">'+esc(vacio)+"</td></tr>";
  }else{
    tbody.innerHTML=vis.map(actFilaHtml).join("");
  }
  const cont=$("actContador"); if(cont)cont.textContent=actContador();
  actActualizarBotones();
}
// Sincroniza el botón «Actualizar seleccionados (N)» y el checkbox general.
function actActualizarBotones(){
  const act=ACTUALIZACIONES;
  const btn=$("btnActSel");
  if(btn){
    const n=act.sel.size;
    btn.disabled=!n||actColaActiva();
    btn.textContent=n?(TR("actualizar_seleccionados")+n+")"):TR("actualizar_seleccionados_2");
  }
  const chkTodo=$("actChkTodo");
  if(chkTodo){
    const selRows=actDatosVisibles().filter(p=>!p.id_truncado);
    chkTodo.checked=selRows.length>0&&selRows.every(p=>act.sel.has(p.id));
    chkTodo.disabled=actColaActiva()||!selRows.length;
  }
}
function renderActLista(){
  const act=ACTUALIZACIONES;
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="actListaTarjeta";
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("act_title") + '</h2>'+
    '<span class="sistema-contador" id="actContador">'+esc(actContador())+"</span></div>"+
    '<div class="sistema-cab-der">'+
    '<label class="sel-todo act-toggle" title="' + esc(TR("act_desconocidas_tip")) + '"><input type="checkbox" id="actChkDesconocidas"'+(act.mostrarDesconocidas?" checked":"")+"> " + TR("act_mostrar_desconocidas") + "</label>"+
    '<input type="text" id="actBuscador" placeholder="' + esc(TR("act_buscar_ph")) + '" value="'+esc(act.filtro)+'">'+
    '<button class="btn btn-mini" id="btnBuscarAct"'+(act.cargando?" disabled":"")+">"+(act.cargando?TR("buscando"):TR("buscar_actualizaciones"))+"</button>"+
    '<button class="btn primario" id="btnActSel">'+TR("act_actualizar_sel")+"</button>"+
    "</div></div>";
  if(act.winget===false){
    h+='<div class="sistema-aviso">⚠ '+esc(act.msg||TR("winget_missing"))+"</div>";
  }else if(act.msg){
    h+='<div class="sistema-estado'+(act.msg.charAt(0)==="⚠"?" error":"")+'">'+esc(act.msg)+"</div>";
  }
  h+='<table class="tabla-act"><thead><tr>'+
     '<th class="th-act-check"><input type="checkbox" id="actChkTodo" title="' + esc(TR("act_chk_todo_tip")) + '"></th>'+
     "<th>" + TR("programa_th") + "</th><th>ID</th><th>" + TR("actual_th") + "</th><th>" + TR("disponible_th") + "</th><th>" + TR("origen_th") + "</th>"+
     '<th class="th-accion">' + TR("accion_th") + '</th></tr></thead><tbody id="actTbody"></tbody></table>';
  t.innerHTML=h;
  $("contenido").appendChild(t);
  actActualizarTbody();
  // El buscador solo repinta el <tbody>: el foco se conserva al escribir.
  $("actBuscador").addEventListener("input",()=>{ ACTUALIZACIONES.filtro=$("actBuscador").value; actActualizarTbody(); });
  $("actChkDesconocidas").addEventListener("change",()=>{ ACTUALIZACIONES.mostrarDesconocidas=$("actChkDesconocidas").checked; actActualizarTbody(); });
  $("btnBuscarAct").addEventListener("click",()=>cargarActualizaciones());
  $("btnActSel").addEventListener("click",()=>actActualizarSeleccionados());
  $("actChkTodo").addEventListener("change",()=>{
    const chk=$("actChkTodo");
    for(const p of actDatosVisibles()){
      if(p.id_truncado)continue;
      if(chk.checked)ACTUALIZACIONES.sel.add(p.id); else ACTUALIZACIONES.sel.delete(p.id);
    }
    actActualizarTbody();
  });
  // Delegación de eventos: checkboxes y botones por fila enlazados por data-id.
  const tbody=$("actTbody");
  tbody.addEventListener("change",ev=>{
    const chk=ev.target.closest("input.chk-act");
    if(!chk)return;
    if(chk.checked)ACTUALIZACIONES.sel.add(chk.dataset.actId); else ACTUALIZACIONES.sel.delete(chk.dataset.actId);
    actActualizarBotones();
  });
  tbody.addEventListener("click",ev=>{
    const btn=ev.target.closest("button[data-act-actualizar]");
    if(!btn||btn.disabled)return;
    actLanzarCola([btn.dataset.actActualizar]);
  });
  return t;
}
// Nombre legible del paquete en curso (id -> nombre desde la lista cargada).
function actNombrePaquete(id){
  if(!id)return "";
  const p=(ACTUALIZACIONES.lista||[]).find(x=>x.id===id);
  return p?(p.nombre+" ("+p.id+")"):String(id);
}
// Bloque de progreso: barra completados/total, indicador activo con nombre y
// cronómetro mm:ss, botón «Detener cola» y salida acumulada con «Copiar
// salida». Durante y después de la ejecución.
function renderActProgreso(){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="actProgresoTarjeta";
  const est=ACTUALIZACIONES.estado;
  const activo=!!(est&&est.activo);
  const cancelando=!!(est&&est.cancelando);
  // v1.6.0: la cola es compartida; en modo «install» la redacción pasa de
  // «actualizaciones/paquetes» a «instalación/apps».
  const esInstal=!!(est&&est.modo==="install");
  const unidad=esInstal?"apps":TR("unidad_paquetes");
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>'+(esInstal?TR("progreso_de_instalacion"):TR("progreso_actualizaciones"))+"</h2></div></div>";
  // v2.1 (M4): estado previo persistido SIN ninguna ejecución (sin cola, sin
  // resultados y sin total) se muestra como «sin ejecuciones», no como
  // «0 / 0 paquetes procesados».
  const sinEjecuciones=!!(est&&!est.activo&&!(est.resultados&&est.resultados.length)&&!(Number(est.total)||0));
  if(!est||sinEjecuciones){
    h+='<div class="subtitulo" style="margin:6px 4px 2px">' + TR("act_no_runs_note") + '</div>';
  }else{
    const total=Number(est.total)||0;
    const comp=Number(est.completados)||0;
    const pct=total?Math.min(100,Math.round(comp/total*100)):0;
    h+='<div class="act-barra" title="'+esc(comp+TR("of_sep")+total+" "+unidad+TR("procesados_suffix"))+'"><div class="act-barra-relleno'+(cancelando?" cancelling":"")+'" style="width:'+pct+'%"></div></div>';
    h+='<div class="act-progreso-txt">'+esc(comp+" / "+total+" "+unidad)+(activo?"":TR("procesados_suffix"))+"</div>";
    if(activo){
      h+='<div class="mant-activo"><span class="mant-pulso"></span><span>' + TR("running_prefix")+esc(actNombrePaquete(est.actual)||"…")+"</span>"+
         (cancelando?'<span class="badge badge-warn">' + TR("act_stopping_pkg") + '</span>':'<span class="mant-tiempo">'+esc(fmtMmSs(est.transcurrida_s))+"</span>")+
         "</div>"+
         '<div class="act-detener-pie"><button class="btn btn-mini" id="btnDetenerAct"'+(cancelando?" disabled":"")+">"+(cancelando?TR("deteniendo_ellipsis"):TR("detener_cola"))+"</button></div>";
    }else if(est.resultados&&est.resultados.length){
      const nOk=est.resultados.filter(r=>r.ok).length;
      const nErr=est.resultados.length-nOk;
      h+='<div class="mant-resultado"><span class="badge '+(nErr?"badge-warn":"badge-ok")+'">'+(cancelando?TR("cancelada"):TR("completada"))+"</span> "+esc(nOk+TR("of_sep")+est.resultados.length+" "+unidad+(esInstal?TR("instalados_suffix"):TR("actualizados_suffix"))+(nErr?" · "+nErr+TR("con_error"):"")+(cancelando?TR("cola_detenida_tras_el_paquete_en_curso"):""))+TR("punto_duracion")+esc(fmtMmSs(est.duracion_s))+"</div>";
      for(const r of est.resultados){
        h+='<div class="act-result"><span class="badge '+(r.ok?"badge-ok":"badge-err")+'">'+(r.ok?"OK":TR("fallo"))+'</span> <span class="act-result-id">'+esc(r.id)+'</span> <span class="act-result-msg'+(r.ok?"":" fallo")+'">'+esc(r.error_tipo==="version_no_determinada"?TR("version_no_determinada"):(r.mensaje||""))+"</span></div>";
        if(!r.ok&&r.comando){
          // Paquete en ámbito de usuario que no pudo actualizarse desde el
          // modo administrador: aviso claro + comando exacto con botón
          // rápido «Copiar comando» (lo copia al portapapeles).
          h+='<div class="act-ambito-fallo">'+
             '<div class="act-ambito-aviso">⚠ '+esc(r.mensaje||TR("el_paquete_esta_instalado_en_el_ambito_de_usuari"))+"</div>"+
             '<div class="act-comando-fila"><code class="act-comando">'+esc(r.comando)+"</code>"+
             '<button class="btn btn-mini" data-act-copiar-comando="'+esc(r.comando)+'" title="' + esc(TR("copiar_cmd_tip")) + '">' + TR("copy_cmd_btn") + '</button></div></div>';
        }
      }
    }
    if(est.error){
      h+='<div class="sistema-estado error">'+esc(TR("error_en_la_cola")+est.error)+"</div>";
    }
  }
  if(est&&est.salida){
    h+='<pre class="salida-sistema" id="actSalida">'+esc(est.salida)+"</pre>"+
       '<div class="mant-salida-pie"><button class="btn btn-mini" id="actCopiar">' + TR("copy_out_btn") + '</button></div>';
  }
  t.innerHTML=h;
  const bd=t.querySelector("#btnDetenerAct");
  if(bd)bd.addEventListener("click",()=>detenerColaAct());
  const bc=t.querySelector("#actCopiar");
  if(bc)bc.addEventListener("click",async()=>{
    const pre=t.querySelector("#actSalida"); if(!pre)return;
    try{
      await api("/api/copy_clipboard",{texto:pre.textContent});
      bc.textContent=TR("copiado"); bc.classList.add("copiado");
      setTimeout(()=>{bc.textContent=TR("copiar_salida");bc.classList.remove("copiado");},1200);
    }catch(e){ /* sin portapapeles: el usuario puede copiar a mano del <pre> */ }
  });
  // Botones rápidos «Copiar comando» del detalle de fallos por ámbito de
  // usuario (cada uno lleva su comando exacto en data-act-copiar-comando).
  t.querySelectorAll("button[data-act-copiar-comando]").forEach(b=>{
    b.addEventListener("click",async()=>{
      const cmd=b.getAttribute("data-act-copiar-comando")||"";
      try{
        await api("/api/copy_clipboard",{texto:cmd});
        b.textContent=TR("copiado"); b.classList.add("copiado");
        setTimeout(()=>{b.textContent=TR("copiar_comando");b.classList.remove("copiado");},1200);
      }catch(e){ /* sin portapapeles: el usuario puede copiar a mano del <code> */ }
    });
  });
  return t;
}
// Reemplaza SOLO la tarjeta de progreso (el polling no repinta la lista).
function reemplazarTarjetaActProgreso(){
  if(TAB!=="actualizaciones")return;
  const viejo=$("actProgresoTarjeta");
  if(viejo)viejo.replaceWith(renderActProgreso());
}
function renderActualizaciones(){
  const cont=$("contenido");
  // renderActLista() se añade a sí misma a #contenido internamente (necesario
  // para enlazar sus controles por getElementById) y devuelve la tarjeta:
  // aquí NO se vuelve a hacer appendChild (duplicaría la tarjeta).
  renderActLista();
  // El bloque de progreso compartido (cola de actualizaciones e instalación de
  // apps) queda justo debajo de la lista de winget, que es su origen principal.
  cont.appendChild(renderActProgreso());
  // v1.6.0: tarjeta «Instalar apps recomendadas» (catálogo CERRADO de winget)
  // debajo de la lista de actualizaciones.
  cont.appendChild(renderRecomendadas());
  // v1.4.0: auditor de drivers y firmware (enlaces oficiales), al final del
  // bloque de winget. Se dibuja siempre (estado inicial + botón «Analizar
  // hardware»); la consulta es bajo demanda, nunca automática.
  cont.appendChild(renderDriversAuditor());
  // Carga diferida: solo en el primer render (sin lista, sin consulta en curso
  // y sin mensaje previo). Si un intento ya falló (msg≠null) NO se re-lanza
  // automáticamente: evita un bucle de peticiones tras un error y deja el
  // refresco en el botón «Buscar actualizaciones».
  if(!ACTUALIZACIONES.lista&&!ACTUALIZACIONES.cargando&&!ACTUALIZACIONES.msg)cargarActualizaciones();
  // v1.6.0: carga diferida del catálogo cerrado de apps recomendadas (una
  // sola vez; un intento fallido no se reintenta en bucle: msg≠null lo frena).
  if(!RECOMENDADAS.cats&&!RECOMENDADAS.cargando&&!RECOMENDADAS.msg)cargarRecomendadas();
  // Si el estado conocido dice que hay cola activa pero el polling no corre
  // (p. ej. se detuvo por un fallo de red), se retoma automáticamente.
  if(actColaActiva()&&!ACTUALIZACIONES.pollTimer)iniciarPollAct();
}
// Al abrir la pestaña «Actualizaciones»: consulta del estado real de la cola
// (retoma el polling si quedó una activa, p. ej. tras recargar la página).
function alAbrirActualizaciones(){ consultarEstadoAct(); }
async function consultarEstadoAct(){
  try{
    const r=await apiGet("/api/actualizaciones/estado");
    ACTUALIZACIONES.estado=r.estado;
    if(r.winget===false)ACTUALIZACIONES.winget=false;
    // v1.6.0: si la cola activa es de instalación de apps, la instantánea
    // alimenta el estado en vivo de la tarjeta «Instalar apps recomendadas».
    if(r.estado&&r.estado.modo==="install")RECOMENDADAS.ultimoInstal=r.estado;
    if(ACTUALIZACIONES.estado&&ACTUALIZACIONES.estado.activo)iniciarPollAct();
  }catch(err){ /* sin conexión: se conserva el último estado conocido */ }
  reemplazarTarjetaActProgreso();
}
// Consulta `winget upgrade` y refresca la lista (limpia la selección).
// Blindada contra congelaciones: guarda de petición duplicada, timeout de
// red con AbortController (130 s > peor caso del backend: 2 × 60 s con el
// fallback de fuente) y `finally` que SIEMPRE restaura `cargando=false`
// repinta, aunque el renderizado lance alguna excepción.
const ACT_TIMEOUT_LISTAR_MS=130000;
async function cargarActualizaciones(){
  if(ACTUALIZACIONES.cargando)return; // ya hay una consulta en curso
  ACTUALIZACIONES.cargando=true; ACTUALIZACIONES.msg=null;
  try{
    if(TAB==="actualizaciones")renderTabs();
    try{
      const r=await apiGet("/api/actualizaciones/listar",ACT_TIMEOUT_LISTAR_MS);
      ACTUALIZACIONES.winget=r.winget!==false;
      if(r.ok){
        ACTUALIZACIONES.lista=r.paquetes||[];
        ACTUALIZACIONES.sel.clear();
        // Fallback de fuente activado en el backend (msstore no respondió a
        // tiempo): informar claramente qué respondió y cuánto tardó.
        if(r.fuente==="winget"){
          ACTUALIZACIONES.msg=TR("microsoft_store_no_respondio_a_tiempo_listado")+
            TR("obtenido_solo_de_la_fuente_winget")+
            (r.duracion_s!=null?" en "+r.duracion_s+" s":"")+".";
        }
      }else if(r.winget===false){
        // winget ausente: estado estructurado con instrucciones de instalación.
        ACTUALIZACIONES.lista=null;
        ACTUALIZACIONES.msg=TR("k")+(r.mensaje||TR("winget_no_disponible_en_este_equipo"));
      }else{
        // winget existe pero el comando falló (timeout/fuente): se conserva la
        // lista anterior y el error se muestra en la tarjeta.
        ACTUALIZACIONES.msg=TR("k")+(r.mensaje||TR("winget_fallo"));
      }
    }catch(err){
      if(err&&err.name==="AbortError"){
        ACTUALIZACIONES.msg=TR("timeout_al_consultar_winget_la_respuesta_tardo")+
          TR("mas_de")+Math.round(ACT_TIMEOUT_LISTAR_MS/1000)+TR("s_intentalo_de_nuevo");
      }else{
        ACTUALIZACIONES.msg=TR("error_al_consultar_winget")+(err&&err.message?err.message:err);
      }
    }
  }finally{
    ACTUALIZACIONES.cargando=false;
    try{ if(TAB==="actualizaciones")renderTabs(); }
    catch(e){ /* el repintado nunca debe dejar la pestaña congelada */ }
  }
}
// Lanza la cola de actualización (individual o por lotes) y arranca el polling.
async function actLanzarCola(ids){
  if(actColaActiva()||!ids||!ids.length)return;
  try{
    await api("/api/actualizaciones/actualizar",{ids});
    ACTUALIZACIONES.msg=null;
    // Estado optimista: los botones quedan deshabilitados y aparece el
    // indicador activo hasta que el primer tick del polling confirme.
    ACTUALIZACIONES.estado={activo:true,cancelando:false,actual:ids[0],
      completados:0,total:ids.length,resultados:[],salida:"",
      transcurrida_s:0,duracion_s:null,error:null};
    ACTUALIZACIONES.sel.clear();
    if(TAB==="actualizaciones")renderTabs();
    iniciarPollAct();
  }catch(err){
    const msg=String(err&&err.message?err.message:err);
    ACTUALIZACIONES.msg=err.status===409?(TR("k")+msg):(TR("error_al_iniciar_la_actualizacion")+msg);
    if(TAB==="actualizaciones")renderTabs();
  }
}
function actActualizarSeleccionados(){ actLanzarCola([...ACTUALIZACIONES.sel]); }
// Cancelación cooperativa: la cola se detiene ENTRE paquetes (el instalador
// en curso termina antes). El backend responde y el polling lo confirma.
async function detenerColaAct(){
  try{
    await api("/api/actualizaciones/cancelar",{});
    if(ACTUALIZACIONES.estado)ACTUALIZACIONES.estado={...ACTUALIZACIONES.estado,cancelando:true};
  }catch(err){
    ACTUALIZACIONES.msg=TR("error_al_detener_la_cola")+(err&&err.message?err.message:err);
  }
  reemplazarTarjetaActProgreso();
}
function iniciarPollAct(){
  if(ACTUALIZACIONES.pollTimer)return;
  ACTUALIZACIONES.pollTimer=setInterval(tickActualizaciones,1500);
}
function detenerPollAct(){
  if(ACTUALIZACIONES.pollTimer){clearInterval(ACTUALIZACIONES.pollTimer);ACTUALIZACIONES.pollTimer=null;}
}
async function tickActualizaciones(){
  let r;
  try{
    r=await apiGet("/api/actualizaciones/estado");
  }catch(err){
    detenerPollAct(); // error de red: se detiene el sondeo, se conserva el estado
    return;
  }
  const antes=ACTUALIZACIONES.estado;
  ACTUALIZACIONES.estado=r.estado;
  if(r.winget===false)ACTUALIZACIONES.winget=false;
  // v1.6.0: cola de instalación de apps recomendadas (modo «install»): se
  // conserva la última instantánea para el estado en vivo de esa tarjeta.
  if(r.estado&&r.estado.modo==="install")RECOMENDADAS.ultimoInstal=r.estado;
  const esInstal=!!(r.estado&&r.estado.modo==="install");
  const termino=!!(antes&&antes.activo&&r.estado&&!r.estado.activo);
  if(!r.estado.activo)detenerPollAct(); // cola terminada
  if(TAB==="actualizaciones"){
    if(termino&&!esInstal){
      // Cola de actualización terminada: refresca automáticamente el listado
      // (los paquetes actualizados desaparecen de winget upgrade). En la cola
      // de instalación el listado no cambia: solo se repinta el estado.
      await cargarActualizaciones();
      return;
    }
    reemplazarTarjetaActProgreso();
    recActualizarEstado();
    // Instalación terminada: redetecta las apps instaladas para que las
    // recién instaladas aparezcan con checkbox desactivado y «Instalada».
    if(termino&&esInstal)cargarRecomendadas();
  }
}

// ---- v1.6.0: «Instalar apps recomendadas» (catálogo CERRADO de winget) -------
// Instalación con un clic de un conjunto cerrado de IDs oficiales
// (APPS_RECOMENDADAS del backend). El servidor valida de nuevo cada id en
// POST /api/actualizaciones/instalar y rechaza con 400 cualquier otro: aquí
// solo se ofrece lo que devuelve GET /api/actualizaciones/recomendadas.
// La instalación REUTILIZA la cola/estado en segundo plano de las
// actualizaciones (modo «install»): el polling compartido
// (tickActualizaciones) alimenta el estado en vivo de esta tarjeta y el
// botón «Detener cola» de la tarjeta de progreso la detiene entre apps.
const RECOMENDADAS={cats:null,cargando:false,sel:new Set(),msg:null,ultimoInstal:null,winget:null,instaladas:null,amdnrRuta:null};
// v2.0.x: AMDNR Launcher ya es una tarjeta NORMAL del catálogo (se instala con
// «Instalar seleccionadas»); no existe estado especial ni sondeo propio.
// Nombre legible de un id del catálogo (mensajes y filas de resultado).
function recNombreApp(id){
  for(const cat of (RECOMENDADAS.cats||[])){
    for(const a of (cat.apps||[]))if(a.id===id)return RECAPP_NOM_TXT(a.nombre);
  }
  return String(id||"");
}
function recContador(){
  const rec=RECOMENDADAS;
  if(rec.winget===false)return TR("winget_no_disponible");
  if(rec.cargando)return TR("consultando_catalogo");
  if(!rec.cats)return TR("catalogo_no_cargado");
  const total=rec.cats.reduce((n,c)=>n+(c.apps||[]).length,0);
  let txt=total+" apps";
  // Detección de instaladas (winget list): solo si el backend la devolvió.
  if(rec.instaladas)txt+=" \u00b7 "+rec.instaladas.size+TRP("instalada_s",rec.instaladas.size);
  if(rec.sel.size)txt+=" \u00b7 "+rec.sel.size+TRP("seleccionada_s",rec.sel.size);
  return txt;
}
// ---- v1.7.x: mosaicos visuales estilo Menú Inicio de Windows 11 -------------
// Emblemas 100% OFFLINE (inline y en /static/icons/, sin ninguna URL externa):
// cada app del catálogo tiene su logo oficial empaquetado localmente (incluido
// dentro del .exe); si faltara el archivo, el respaldo automático es la baldosa
// redondeada del color característico con sus iniciales. La selección se pinta con
// borde azul #0a84ff y badge «✓» (refleja el contador de «Instalar
// seleccionadas (N)»).
const MOSAICO_COLORES={
  "Brave.Brave":"#fb542b",
  "Mozilla.Firefox":"#e66000",
  "Google.Chrome":"#4285f4",
  "Valve.Steam":"#1a9fff",
  "Discord.Discord":"#5865f2",
  "EpicGames.EpicGamesLauncher":["#e8e8e8","#161616"],
  "OBSProject.OBSStudio":"#565660",
  "Overwolf.CurseForge":"#f1621c",
  "7zip.7zip":"#2e7cd6",
  "VideoLAN.VLC":"#f07800",
  "Notepad++.Notepad++":"#3fa45b",
  "voidtools.Everything":"#2f8fe8",
  "Microsoft.PowerToys":"#7b52ab",
  "Microsoft.VisualStudioCode":"#0078d4",
  "RARLab.WinRAR":"#c8102e",
  "EclipseAdoptium.Temurin.21.JRE":"#e76f00",
  "OpenAI.ChatGPT":"#10a37f",
  "Anthropic.Claude":"#d97757",
  "Google.GeminiDesktop":"#8e75ff",
  "Google.Antigravity":"#4f8cff",
  "Ollama.Ollama":["#f2f2f2","#161616"],
  "ElementLabs.LMStudio":"#6e56cf",
  "Microsoft.PowerShell":"#2e6db4",
  "Git.Git":"#f05133",
  "OpenJS.NodeJS.LTS":"#3c873a",
  "Python.PythonInstallManager":"#3776ab",
  "Rustlang.Rustup":"#ce422b",
  "Microsoft.VisualStudio.2022.BuildTools":"#844fba",
  "JRSoftware.InnoSetup":"#1f6fb2",
  "Roblox.RobloxStudio":"#e2231a",
  "DEVCOM.Lua":"#02569c",
  "Niko1221.Strata":"#d08c3a",
  "Anomaly.OpenCode":"#cf5a2c",
  // Bloatware opcional (tarjeta de Ajustes):
  "Microsoft.Copilot":"#3b78f1",
  "Microsoft.BingNews":"#008373",
  "Microsoft.BingWeather":"#f2a900",
  "Microsoft.Getstarted":"#3fa0dd",
  "Microsoft.MicrosoftSolitaireCollection":"#107c10",
  "Clipchamp.Clipchamp":"#4b53c0",
  "Microsoft.People":"#0d7bd7",
  "Microsoft.Todos":"#1e8f4e",
  // v2.0.x: AMDNR Launcher (id real del catálogo «AMDNR»; el viejo typo
  // «AMDRN» rompía el mosaico y caía en el monograma naranja de respaldo):
  "AMDNR":"#f97316",
};
// Iniciales del emblema genérico (máx. 2 caracteres): siglas conocidas o
// primeras letras de las palabras del nombre.
const MOSAICO_INICIALES={
  "7zip.7zip":"7Z","VideoLAN.VLC":"VLC","Notepad++.Notepad++":"N+",
  "voidtools.Everything":"Ev","Microsoft.PowerToys":"PT",
  "Microsoft.VisualStudioCode":"VS","RARLab.WinRAR":"WR",
  "EclipseAdoptium.Temurin.21.JRE":"J","OpenAI.ChatGPT":"AI",
  "Anthropic.Claude":"AI","ElementLabs.LMStudio":"LM",
  "Microsoft.PowerShell":"PS","OpenJS.NodeJS.LTS":"JS",
  "Python.PythonInstallManager":"Py","Rustlang.Rustup":"Rs",
  "Microsoft.VisualStudio.2022.BuildTools":"VS","JRSoftware.InnoSetup":"IS",
  "Roblox.RobloxStudio":"R","DEVCOM.Lua":"L",
  "Microsoft.Copilot":"C","Microsoft.BingNews":"BN","Microsoft.BingWeather":"BW",
  "Microsoft.Getstarted":"GS","Microsoft.MicrosoftSolitaireCollection":"SC",
  "Clipchamp.Clipchamp":"C","Microsoft.People":"P","Microsoft.Todos":"TD",
};
function mosaicoIniciales(id,nombre){
  if(MOSAICO_INICIALES[id])return MOSAICO_INICIALES[id];
  const p=String(nombre||id||"?").replace(/[^\p{L}\p{N} ]/gu," ").trim().split(/\s+/);
  return ((p[0]||"?")[0]+(p[1]?p[1][0]:"")).toUpperCase();
}
// Emblema SVG inline (sin URLs externas): fondo redondeado del color
// característico + iniciales. `fg` opcional para emblemas de fondo claro.
function mosaicoSvg(id,nombre,fg){
  const c=MOSAICO_COLORES[id]||"#5e5ce6";
  const color=Array.isArray(c)?c[0]:c;
  const texto=Array.isArray(c)?c[1]:(fg||"#ffffff");
  const ini=mosaicoIniciales(id,nombre);
  const tam=ini.length>1?15:17;
  return '<svg class="mos-ico" viewBox="0 0 40 40" width="34" height="34" role="img" aria-hidden="true">'+
    '<rect x="1" y="1" width="38" height="38" rx="9" fill="'+esc(color)+'" stroke="rgba(255,255,255,.14)"/>'+
    '<text x="20" y="21" text-anchor="middle" dominant-baseline="central" '+
    'font-family="Segoe UI,Arial,sans-serif" font-size="'+tam+'" font-weight="700" fill="'+esc(texto)+'">'+
    esc(ini)+"</text></svg>";
}
// Extensiones exactas de los logos locales no-.svg (evita HTTP 404 en red).
const REC_ICON_EXT={
  "AMDNR":".png",
  "JRSoftware.InnoSetup":".png",
  "Microsoft.PowerShell":".png",
  "Microsoft.PowerToys":".png",
  "Microsoft.VisualStudioCode":".png",
  "Niko1221.Strata":".png",
  "Orbmu2k.nvidiaProfileInspector":".ico",
  "RARLab.WinRAR":".png",
  "REALiX.HWiNFO":".png",
  "Rem0o.FanControl":".png",
  "voidtools.Everything":".png",
  "Wagnardsoft.DisplayDriverUninstaller":".png"
};
const REC_APP_NOTA_I18N={
  "ImputNet.Helium":"rec_nota_helium"
};
// Logo oficial local: /static/icons/<winget-id>.svg|.png|.ico (empaquetado en el
// .exe vía Tauri; se sirve desde assets/static/icons/ por el micro-servidor).
function recLogoHtml(a){
  const ext=REC_ICON_EXT[a.id]||".svg";
  return '<img class="rec-tile-img" src="/static/icons/'+esc(a.id)+ext+'" alt="'+esc(RECAPP_NOM_TXT(a.nombre))+'" width="36" height="36">';
}
// Cadena de respaldo automática: .svg fallido → se reintenta con .png → con
// .ico (el logo oficial de NVIDIA Profile Inspector solo existe como .ico);
// si también falla, se quita el <img> y queda visible el monograma inline que
// está apilado debajo (misma celda de la grilla .rec-tile-ico).
function recLogoFallback(img){
  const src=String(img.getAttribute&&img.getAttribute("src")||img.src||"");
  if(/\.svg$/.test(src))img.src=src.replace(/\.svg$/,".png");
  else if(/\.png$/.test(src))img.src=src.replace(/\.png$/,".ico");
  else img.remove();
}
// Cuando el logo oficial carga bien, se oculta el monograma apilado debajo
// para que el mosaico muestre SOLO la imagen; el monograma queda como respaldo
// únicamente cuando la imagen falla (recLogoFallback lo quita del DOM).
function recLogoListo(img){
  const caja=img.closest?img.closest(".rec-tile-ico"):img.parentElement;
  const mono=caja&&caja.querySelector?caja.querySelector(".mos-ico"):null;
  if(mono)mono.style.display="none";
}
// Sustituye los manejadores inline (onload/onerror) por listeners en fase de
// captura sobre document: CSP con script-src 'self' bloquea el código inline,
// pero los listeners delegados siguen disparando recLogoListo/recLogoFallback
// al cargar o fallar cualquier <img class="rec-tile-img"> (cadena .svg→.png→.ico).
if(typeof document!=="undefined"&&document.addEventListener){
  document.addEventListener("load",function(e){
    const t=e.target;
    if(t&&t.classList&&t.classList.contains("rec-tile-img"))recLogoListo(t);
  },true);
  document.addEventListener("error",function(e){
    const t=e.target;
    if(t&&t.classList&&t.classList.contains("rec-tile-img"))recLogoFallback(t);
  },true);
}
// Orden de secciones pedido para la cuadrícula de mosaicos (las categorías
// desconocidas del backend se añaden al final conservando su orden relativo).
const REC_ORDEN_CATS=["Navegadores","Juegos y streaming","IA y Asistentes",
                      "Utilidades esenciales","Terminal y línea de comandos",
                      "Desarrollo e IA"];
// v2.0.x: orden natural de nombres — ESPEJO EXACTO del comparador Rust
// `orden_natural_nombres` (backend): nombres que empiezan por letra van
// A–Z (sin distinguir mayúsculas ni acentos); los que empiezan por dígito
// van SIEMPRE al final, ascendentes por su prefijo numérico (así «7-Zip»
// queda DESPUÉS de «WinRAR» en «Utilidades esenciales»).
function normalizarNombreJS(s){
  return String(s==null?"":s).toLowerCase()
    .replace(/[áàâäã]/g,"a").replace(/[éèêë]/g,"e")
    .replace(/[íìîï]/g,"i").replace(/[óòôöõ]/g,"o")
    .replace(/[úùûü]/g,"u").replace(/ñ/g,"n").replace(/ç/g,"c");
}
function ordenNaturalNombres(a,b){
  const na=normalizarNombreJS(a),nb=normalizarNombreJS(b);
  const digA=/^[0-9]/.test(na),digB=/^[0-9]/.test(nb);
  if(!digA&&!digB)return na<nb?-1:(na>nb?1:0);
  if(digA&&!digB)return 1;
  if(!digA&&digB)return -1;
  const pa=parseInt(na,10),pb=parseInt(nb,10); // prefijo numérico como número
  return (pa-pb)||na.localeCompare(nb);
}
function recCatsOrdenadas(){
  const cats=RECOMENDADAS.cats||[];
  const idx=c=>{const i=REC_ORDEN_CATS.indexOf(c&&c.categoria);return i<0?99:i;};
  // v2.0.x: las apps de cada sección se ordenan con el comparador natural
  // compartido con el backend (letras A–Z; dígitos al final: «7-Zip» último).
  return cats.map((c,i)=>({c,i})).sort((a,b)=>idx(a.c)-idx(b.c)||a.i-b.i)
    .map(x=>({...x.c,apps:[...(x.c.apps||[])]
      .sort((a,b)=>ordenNaturalNombres(a&&a.nombre,b&&b.nombre))}));
}
// Mosaico de app: botón con emblema SVG en color, nombre centrado y badge de
// selección «✓» (azul #0a84ff) o «Instalada» si ya está en el equipo
// (deshabilitado). También se deshabilita si hay una cola activa.
// v2.0.x: TODAS las apps del catálogo (incluido AMDNR Launcher) comparten
// esta tesela normal: clic para seleccionar → «Instalar seleccionadas».
function recAppHtml(a,bloqueado){
  const rec=RECOMENDADAS;
  const instalada=!!(rec.instaladas&&rec.instaladas.has(a.id));
  const sel=rec.sel.has(a.id)&&!instalada;
  const deshab=bloqueado||instalada;
  // La nota informativa de la app (p. ej. Helium) vive SOLO aquí, en el
  // atributo title de la tarjeta: ya no hay subtítulos sueltos bajo la
  // categoría ni mosaicos especiales con botones propios.
  const notaTxt=REC_APP_NOTA_I18N[a.id]?TR(REC_APP_NOTA_I18N[a.id]):(a.nota||"");
  const nota=notaTxt?(" — "+notaTxt):"";
  const titulo=instalada
    ?t("rec_ya_instalada_titulo")+nota
    :(bloqueado?TR("ya_hay_una_cola_en_ejecucion")
               :TR("instalar_quote")+RECAPP_NOM_TXT(a.nombre)+TR("ultima_version_oficial")+nota);
  return '<button type="button" class="rec-tile'+(sel?" seleccionada":"")+(instalada?" instalada":"")+'"'+
    ' data-rec-id="'+esc(a.id)+'" title="'+esc(titulo)+'"'+(deshab?" disabled":"")+">"+
    '<span class="rec-tile-ico">'+mosaicoSvg(a.id,a.nombre)+recLogoHtml(a)+"</span>"+
    '<span class="rec-tile-nom">'+esc(RECAPP_NOM_TXT(a.nombre))+"</span>"+
    (instalada
      ?'<span class="badge badge-ok rec-tile-inst">'+esc(t("instalada"))+'</span>'
      :'<span class="rec-tile-marca" aria-hidden="true">✓</span>')+
    "</button>";
}
// Estado en vivo de la tarjeta: barra + indicador activo mientras se instala
// (o fila de resultado al terminar), reutilizando las clases de la tarjeta de
// progreso compartida. «ultimoInstal» solo se rellena en modo «install».
function recEstadoHtml(){
  const est=RECOMENDADAS.ultimoInstal;
  if(!est)return "";
  const activo=!!est.activo;
  const cancelando=!!est.cancelando;
  let h="";
  const total=Number(est.total)||0;
  const comp=Number(est.completados)||0;
  if(activo||total){
    const pct=total?Math.min(100,Math.round(comp/total*100)):0;
    h+='<div class="act-barra" title="'+esc(comp+TR("of_sep")+total+TR("apps_procesadas"))+'"><div class="act-barra-relleno'+(cancelando?" cancelling":"")+'" style="width:'+pct+'%"></div></div>';
    h+='<div class="act-progreso-txt">'+esc(comp+" / "+total+" apps")+(activo?"":TR("instaladas_suffix"))+"</div>";
  }
  if(activo){
    h+='<div class="mant-activo"><span class="mant-pulso"></span><span>'+TR("instalando_prefix")+esc(recNombreApp(est.actual)||"…")+"</span>"+
       (cancelando?'<span class="badge badge-warn">' + TR("act_stopping_app") + '</span>':'<span class="mant-tiempo">'+esc(fmtMmSs(est.transcurrida_s))+"</span>")+
       "</div>"+
       '<div class="act-detener-pie"><button class="btn btn-mini" id="btnRecDetener"'+(cancelando?" disabled":"")+">"+(cancelando?TR("deteniendo_ellipsis"):TR("detener_cola"))+"</button></div>";
  }else if(est.resultados&&est.resultados.length){
    const nOk=est.resultados.filter(r=>r.ok).length;
    const nErr=est.resultados.length-nOk;
    h+='<div class="mant-resultado"><span class="badge '+(nErr?"badge-warn":"badge-ok")+'">'+(cancelando?TR("cancelada"):TR("completada"))+"</span> "+esc(nOk+" de "+est.resultados.length+TRP("app_s_instaladas",est.resultados.length)+(nErr?" · "+nErr+TR("con_error"):"")+(cancelando?TR("cola_detenida_tras_la_app_en_curso"):""))+TR("punto_duracion")+esc(fmtMmSs(est.duracion_s))+"</div>";
    for(const r of est.resultados){
      h+='<div class="act-result"><span class="badge '+(r.ok?"badge-ok":"badge-err")+'">'+(r.ok?"OK":TR("fallo"))+'</span> <span class="act-result-id">'+esc(recNombreApp(r.id))+' ('+esc(r.id)+')</span> <span class="act-result-msg'+(r.ok?"":" fallo")+'">'+esc(r.error_tipo==="version_no_determinada"?TR("version_no_determinada"):(r.mensaje||""))+"</span></div>";
    }
  }
  if(est.error)h+='<div class="sistema-estado error">'+esc(TR("error_en_la_instalacion")+est.error)+"</div>";
  // v2.0.x: AMDNR Launcher se guarda DIRECTAMENTE en la raíz de Descargas
  // (<Descargas>\AMDNR-Launcher.exe, sin subcarpetas): aviso visible en el
  // resumen inferior con la ruta exacta + botón compacto «Abrir carpeta».
  if(RECOMENDADAS.instaladas&&RECOMENDADAS.instaladas.has("AMDNR")){
    const ruta=RECOMENDADAS.amdnrRuta||TR("tu_carpeta_de_descargas");
    h+='<div class="sistema-aviso rec-amdnr-aviso">'+
       '<span>' + TR("rec_amdnr_saved")+esc(ruta)+TR("rec_amdnr_saved_tail") + "</span>"+
       '<button class="btn btn-mini" id="btnRecAbrirCarpeta" type="button">'+esc(t("abrir_carpeta"))+'</button></div>';
  }
  return h;
}
// Enlaza el botón «Abrir carpeta» del aviso de AMDNR: el HTML de #recEstado
// se repinta (polling de la cola), así que hay que re-enlazar en cada pintado.
function recEnlazarAbrirCarpeta(raiz){
  const b=raiz&&raiz.querySelector?raiz.querySelector("#btnRecAbrirCarpeta"):null;
  if(b&&!b._amdnrEnlazado){
    b._amdnrEnlazado=true;
    b.addEventListener("click",()=>recAbrirCarpetaAmdnr());
  }
}
// POST /api/actualizaciones/amdnr/abrir_carpeta: el Explorador abre la raíz
// de Descargas con el .exe seleccionado (/select). Nunca lanza.
async function recAbrirCarpetaAmdnr(){
  try{
    await api("/api/actualizaciones/amdnr/abrir_carpeta",{});
  }catch(err){
    RECOMENDADAS.msg=TR("no_se_pudo_abrir_la_carpeta")+(err&&err.message?err.message:err);
    const viejo=$("recTarjeta");
    if(viejo&&TAB==="actualizaciones")viejo.replaceWith(renderRecomendadas());
  }
}
// Repinta SOLO el bloque de estado en vivo (lo usa el polling compartido).
function recActualizarEstado(){
  const z=$("recEstado");
  if(z)z.innerHTML=recEstadoHtml();
  recEnlazarAbrirCarpeta(z||document);
  const bd=$("btnRecDetener");
  if(bd)bd.addEventListener("click",()=>detenerColaAct());
}
// Tarjeta completa del catálogo (se añade con appendChild desde
// renderActualizaciones; los controles se enlazan por querySelector).
const RECCAT_TXT={"Navegadores":"reccat_navegadores","Juegos y streaming":"reccat_juegos","IA y Asistentes":"reccat_ia","Utilidades esenciales":"reccat_utilidades","Terminal y línea de comandos":"reccat_terminal","Desarrollo e IA":"reccat_desarrollo"};
const RECCAT_DESC={"Terminal y línea de comandos":"reccat_terminal_d"};
function recCatTxt(c){const k=RECCAT_TXT[c];return k?TR(k):(c||"");}
function recCatDesc(c){const k=RECCAT_DESC[c];if(k)return TR(k);return "";}
function renderRecomendadas(){
  const rec=RECOMENDADAS;
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="recTarjeta";
  const cola=actColaActiva();
  const bloqueado=cola||rec.cargando;
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("rec_title") + '</h2>'+
    '<span class="sistema-contador" id="recContador">'+esc(recContador())+"</span></div>"+
    '<div class="sistema-cab-der"><button class="btn primario" id="btnRecInstalar"'+(bloqueado||!rec.sel.size?" disabled":"")+' title="' + esc(TR("rec_btn_tip")) + '">' + TR("rec_btn") + '</button></div></div>';
  if(rec.winget===false){
    h+='<div class="sistema-aviso">⚠ '+esc(rec.msg||TR("rec_winget_missing"))+"</div>";
  }else{
    h+='<div class="drv-aviso">' + TR("rec_catalog_note") + '</div>';
  }
  if(rec.msg&&rec.winget!==false)h+='<div class="sistema-estado'+(rec.msg.charAt(0)==="⚠"?" error":"")+'">'+esc(rec.msg)+"</div>";
  h+='<div id="recCategorias" class="rec-cats">';
  if(rec.cargando){
    h+='<div class="drv-vacio">' + TR("rec_loading") + '</div>';
  }else if(rec.winget===false){
    h+='<div class="drv-vacio">' + TR("rec_winget_nodrv") + '</div>';
  }else if(!rec.cats){
    h+='<div class="drv-vacio">'+esc(rec.msg||TR("rec_catalog_err"))+"</div>";
  }else{
    // v1.7.x: cuadrícula de mosaicos estilo Menú Inicio, con las secciones en
    // el orden pedido (Navegadores, Juegos y streaming, IA y Asistentes,
    // Utilidades esenciales, Terminal y línea de comandos, Desarrollo e IA).
    h+=recCatsOrdenadas().map(cat=>
      '<div class="rec-cat"><div class="rec-cat-titulo">'+esc(recCatTxt(cat.categoria))+"</div>"+
      (cat.descripcion?'<div class="rec-cat-desc">'+esc(RECCAT_DESC[cat.categoria]?TR(RECCAT_DESC[cat.categoria]):cat.descripcion)+"</div>":"")+
      '<div class="rec-grid">'+(cat.apps||[]).map(a=>recAppHtml(a,bloqueado)).join("")+"</div></div>").join("");
  }
  h+="</div>";
  h+='<div id="recEstado">'+recEstadoHtml()+"</div>";
  t.innerHTML=h;
  recEnlazarAbrirCarpeta(t);
  // SIEMPRE querySelector sobre la tarjeta nueva: la anterior (mismo id)
  // puede seguir en el DOM hasta el replaceWith del llamador.
  const btn=t.querySelector("#btnRecInstalar");
  if(btn)btn.addEventListener("click",()=>recInstalarSeleccionadas());
  const bd=t.querySelector("#btnRecDetener");
  if(bd)bd.addEventListener("click",()=>detenerColaAct());
  // Delegación: el clic en un mosaico conmuta la selección sin repintar la
  // tarjeta (se conserva el foco/scroll); el borde azul y el badge «✓» los
  // controla la clase .seleccionada y se actualiza el contador del botón
  // «Instalar seleccionadas (N)».
  const cats=t.querySelector("#recCategorias");
  if(cats)cats.addEventListener("click",ev=>{
    const tile=ev.target.closest("button.rec-tile");
    if(!tile||tile.disabled)return;
    const id=tile.dataset.recId;
    if(RECOMENDADAS.sel.has(id))RECOMENDADAS.sel.delete(id);
    else RECOMENDADAS.sel.add(id);
    tile.classList.toggle("seleccionada",RECOMENDADAS.sel.has(id));
    const cont=$("recContador");
    if(cont)cont.textContent=recContador();
    const b=t.querySelector("#btnRecInstalar");
    if(b){
      const n=RECOMENDADAS.sel.size;
      b.disabled=!n||actColaActiva();
      b.textContent=n?(TR("instalar_seleccionadas_pfx")+n+")"):TR("rec_btn");
    }
  });
  return t;
}
// Carga diferida del catálogo (GET /api/actualizaciones/recomendadas): una
// sola vez por sesión de pestaña; ante un error no se reintenta en bucle
// (msg≠null bloquea el reintento automático de renderActualizaciones).
async function cargarRecomendadas(){
  if(RECOMENDADAS.cargando)return;
  RECOMENDADAS.cargando=true; RECOMENDADAS.msg=null;
  try{
    // «winget list» del backend puede tardar hasta su timeout (60 s):
    // margen de 75 s para no abortar una detección legítima.
    const r=await apiGet("/api/actualizaciones/recomendadas",75000);
    RECOMENDADAS.winget=r.winget!==false;
    RECOMENDADAS.cats=r.ok?(r.categorias||[]):null;
    // v2.0.x: ruta exacta de AMDNR (raíz de Descargas) para el aviso inferior.
    RECOMENDADAS.amdnrRuta=r.amdnr_ruta||null;
    // Detección de apps ya instaladas: el backend combina la detección local
    // (AMDNR) con «winget list». v2.0.x: si winget list FALLÓ durante el
    // refresco (winget_fallo), se FUSIONA con la última detección conocida
    // en lugar de reemplazarla/vaciarla — así las píldoras «Instalada» no
    // desaparecen de golpe cuando winget tarda o falla.
    const previas=RECOMENDADAS.instaladas;
    if(Array.isArray(r.instaladas)){
      const nuevas=new Set(r.instaladas);
      if(r.winget_fallo&&previas)for(const id of previas)nuevas.add(id);
      RECOMENDADAS.instaladas=nuevas;
    }else if(r.winget_fallo&&previas){
      // Sin detección alguna y winget en fallo: se conserva la última conocida.
    }else{
      RECOMENDADAS.instaladas=null;
    }
    if(r.ok&&RECOMENDADAS.winget===false){
      RECOMENDADAS.msg=TR("rec_winget_err");
    }
  }catch(err){
    RECOMENDADAS.msg=TR("rec_catalog_err_pfx")+(err&&err.message?err.message:err);
  }finally{
    RECOMENDADAS.cargando=false;
    const viejo=$("recTarjeta");
    if(viejo&&TAB==="actualizaciones")viejo.replaceWith(renderRecomendadas());
  }
}
// Instala las apps marcadas (con confirmación previa que lista los nombres).
// Reutiliza la cola compartida: estado optimista en modo «install» + polling.
async function recInstalarSeleccionadas(){
  const rec=RECOMENDADAS;
  // v2.0.x: filtro DEFENSIVO: una app ya instalada (detectada en el equipo)
  // nunca se re-instala aunque su tesela estuviera marcada en sel.
  const ids=[...rec.sel].filter(id=>!(rec.instaladas&&rec.instaladas.has(id)));
  if(!ids.length||actColaActiva())return;
  const nombres=ids.map(id=>"· "+recNombreApp(id)+" ("+id+")").join("\n");
  if(!window.confirm(TR("se_instalaran")+ids.length+TRP("app_s_con_winget_ultima_version_oficial_en_silen",ids.length)+nombres+TR("continuar_2")))return;
  try{
    const r=await api("/api/actualizaciones/instalar",{ids});
    rec.msg=null;
    if(r.simulado){
      // DRY_RUN: el backend solo simuló (no se lanzó ningún instalador).
      rec.msg="✓ "+(r.mensaje||TR("simulacion_dry_run_no_se_instalo_nada"));
    }else{
      ACTUALIZACIONES.estado={activo:true,cancelando:false,actual:ids[0],
        completados:0,total:ids.length,resultados:[],salida:"",
        transcurrida_s:0,duracion_s:null,error:null,modo:"install"};
      RECOMENDADAS.ultimoInstal=ACTUALIZACIONES.estado;
      rec.sel.clear();
      iniciarPollAct();
    }
  }catch(err){
    const msg=String(err&&err.message?err.message:err);
    rec.msg=err.status===400||err.status===409?(TR("k")+msg):(TR("error_al_iniciar_la_instalacion")+msg);
  }
  const viejo=$("recTarjeta");
  if(viejo&&TAB==="actualizaciones"){
    viejo.replaceWith(renderRecomendadas());
    reemplazarTarjetaActProgreso();
  }
}

// ---- v1.4.0: Auditor de drivers y firmware (enlaces oficiales) --------------
// Tarjeta informativa de la pestaña «Actualizaciones» (debajo del bloque de
// winget, que NO se toca): una sola consulta LOCAL al inventario de hardware
// (GET /api/actualizaciones/drivers) y enlaces a portales OFICIALES del
// fabricante por componente. DSTForge nunca descarga ni flashea drivers/BIOS:
// aquí no hay instaladores de terceros ni descargas automáticas.
// La carga es BAJO DEMANDA (botón «Analizar hardware»): entrar en la pestaña
// no dispara ninguna petición de esta tarjeta.
const DRIVERS={datos:null,cargando:false,msg:null};
// El backend acota la consulta con 120 s; el AbortController da margen extra.
const DRIVERS_TIMEOUT_MS=140000;
// Badge de antigüedad del driver (clave -> clase; la etiqueta viene del
// backend: «Reciente», «Al día», «Antiguo (>18 m)», «Sin fecha»).
const DRVAGE_TXT={reciente:"drv_reciente",al_dia:"drv_al_dia",antiguo:"drv_antiguo",sin_fecha:"sin_fecha"};
function drvBadgeAntiguedad(item){
  const a=String((item&&item.antiguedad)||"sin_fecha");
  const txt=(DRVAGE_TXT[a]?TR(DRVAGE_TXT[a]):"")||((item&&item.antiguedad_txt)||TR("sin_fecha"));
  const cls={reciente:"badge-ok",al_dia:"badge-info",antiguo:"badge-warn",sin_fecha:"badge-muted"}[a]||"badge-muted";
  return '<span class="badge '+cls+'">'+esc(txt)+"</span>";
}
// Botón «Soporte oficial»/«Utilidad oficial»: solo si el resolvedor devolvió
// una URL https:// del catálogo cerrado (nunca espejos ni terceros) y siempre
// con target="_blank" rel="noopener noreferrer".
function drvBotonEnlace(item,etiqueta){
  const url=String((item&&item.enlace)||"");
  if(!/^https:\/\//.test(url))return "";
  // v2.0.x: WebView2 bloquea <a target="_blank">: el botón POSTea la URL al
  // backend (/api/actualizaciones/abrir_url), que la valida contra la
  // whitelist ESTRICTA del catálogo de portales oficiales y la abre con
  // ShellExecuteW (verbo «open») en el navegador predeterminado.
  return '<button class="btn btn-mini" data-drv-abrir="'+esc(url)+'" title="' + esc(TR("drv_open_tip")) + '">'+esc(etiqueta)+"</button>";
}
// Botón «Copiar modelo»: siempre disponible (aunque no haya enlace oficial,
// el usuario puede buscar él mismo el modelo en el portal del fabricante).
// `texto` es la cadena ÚTIL que se copia: modelo real + versión/firmware
// actuales (p. ej. «AMD Radeon RX 9060 XT | Driver 32.0.32029.2010
// (2026-11-17)»), no solo el nombre pelado.
function drvBotonCopiar(texto){
  const m=String(texto||"").trim();
  if(!m)return "";
  return '<button class="btn btn-mini" data-drv-copiar="'+esc(m)+'" title="'+esc(t("copiar_modelo"))+'">'+esc(t("copiar_modelo"))+"</button>";
}
// Fecha entre paréntesis para las cadenas de copiado (« (2026-11-17)»; «»
// si el componente no trae fecha).
function drvParteFecha(fecha){
  const s=String(fecha||"").trim();
  return s?(" ("+s+")"):"";
}
// Cadena útil de GPU / red / audio: <nombre real> | Driver <versión>
// (<fecha>). Para GPU se prefiere la versión comercial (Adrenalin/GeForce)
// sobre la WDDM; sin versión solo se copia el nombre.
function drvTextoDriver(item){
  const it=item||{};
  const nom=String(it.nombre||"").trim();
  const v=String(it.version_comercial||it.driver_version||"").trim();
  if(!v)return nom;
  return nom+" | Driver "+v+drvParteFecha(it.fecha);
}
// Cadena útil de placa base/BIOS: <fabricante> <modelo> | BIOS <versión>
// (<fecha>) — p. ej. «ASUSTeK COMPUTER INC. TUF GAMING B650-PLUS WIFI |
// BIOS 4004 (2026-09-15)».
function drvTextoPlaca(p){
  const it=p||{};
  const nom=[it.fabricante,it.modelo].filter(Boolean).join(" ").trim()||TR("placa_base");
  const b=String(it.bios_version||"").trim();
  if(!b)return nom;
  return nom+" | BIOS "+b+drvParteFecha(it.bios_fecha);
}
// Cadena útil de disco: <modelo> | Firmware <revisión>.
function drvTextoDisco(d){
  const it=d||{};
  const m=String(it.modelo||"").trim()||TR("disco");
  const f=String(it.firmware||"").trim();
  if(!f)return m;
  return m+" | Firmware "+f;
}
// Versiones + fecha + badge (filas de GPU, red y audio). La versión comercial
// (Adrenalin/GeForce) se destaca cuando existe; la WDDM se muestra debajo.
function drvMetaDriver(item){
  const vc=String((item&&item.version_comercial)||"").trim();
  const v=String((item&&item.driver_version)||"").trim();
  const f=String((item&&item.fecha)||"").trim();
  let h="";
  if(vc)h+='<span class="drv-version-comercial">'+esc(vc)+"</span>";
  if(v)h+='<span class="drv-version">'+esc(v)+"</span>";
  if(!vc&&!v)h+='<span class="drv-version">' + TR("drv_no_version") + '</span>';
  h+='<span class="drv-fecha">'+esc(f||TR("sin_fecha"))+"</span>"+drvBadgeAntiguedad(item);
  return h;
}
function drvFilaGpu(g){
  return '<div class="drv-fila"><div class="drv-fila-info">'+
    '<div class="drv-fila-nom">'+esc(g.nombre||TR("tarjeta_grafica"))+"</div>"+
    '<div class="drv-fila-meta">'+drvMetaDriver(g)+"</div></div>"+
    '<div class="drv-fila-acciones">'+drvBotonEnlace(g,t("soporte_oficial"))+drvBotonCopiar(drvTextoDriver(g))+"</div></div>";
}
// Red y audio: el título es el nombre REAL del hardware (Name) y la conexión
// de Windows (NetConnectionID: «Ethernet», «Wi-Fi») se muestra como etiqueta
// discreta junto al nombre —nunca lo reemplaza—.
function drvFilaRedAudio(d){
  const cx=String(d.conexion||"").trim();
  return '<div class="drv-fila"><div class="drv-fila-info">'+
    '<div class="drv-fila-nom">'+esc(d.nombre||TR("dispositivo"))+
    (cx?' <span class="drv-conexion" title="' + esc(TR("drv_win_connection_tip")) + '">'+esc(cx)+"</span>":"")+
    "</div>"+
    '<div class="drv-fila-meta">'+drvMetaDriver(d)+"</div></div>"+
    '<div class="drv-fila-acciones">'+drvBotonEnlace(d,t("soporte_oficial"))+drvBotonCopiar(drvTextoDriver(d))+"</div></div>";
}
// Placa base y BIOS: fabricante + modelo exacto, versión y fecha de BIOS y
// nota de precaución (flashear el BIOS es irreversible si algo falla).
function drvBloquePlacaBios(p){
  const titulo=[p.fabricante,p.modelo].filter(Boolean).join(" · ")||"Placa base";
  return '<div class="drv-fila"><div class="drv-fila-info">'+
    '<div class="drv-fila-nom">'+esc(titulo)+"</div>"+
    '<div class="drv-fila-meta"><span class="drv-version">BIOS: '+esc(p.bios_version||"—")+"</span>"+
    '<span class="drv-fecha">'+esc(p.bios_fecha||TR("sin_fecha"))+"</span></div>"+
    '<div class="drv-nota">' + TR("drv_bios_note") + '</div>'+
    "</div>"+
    '<div class="drv-fila-acciones">'+drvBotonEnlace(p,t("soporte_oficial"))+drvBotonCopiar(drvTextoPlaca(p))+"</div></div>";
}
// Almacenamiento: modelo, revisión de firmware e interfaz + «Utilidad oficial».
function drvFilaDisco(d){
  return '<div class="drv-fila"><div class="drv-fila-info">'+
    '<div class="drv-fila-nom">'+esc(d.modelo||TR("disco"))+"</div>"+
    '<div class="drv-fila-meta"><span class="drv-version">Firmware: '+esc(d.firmware||"—")+"</span>"+
    '<span class="drv-fecha">'+esc(d.interfaz||"—")+"</span></div></div>"+
    '<div class="drv-fila-acciones">'+drvBotonEnlace(d,t("utilidad_oficial"))+drvBotonCopiar(drvTextoDisco(d))+"</div></div>";
}
function drvSeccion(titulo,cuerpo){
  return '<div class="drv-seccion"><div class="drv-seccion-titulo">'+esc(titulo)+"</div>"+cuerpo+"</div>";
}
// Contenido de la tarjeta: estado de carga, error del backend o las secciones
// pobladas (GPU / placa+BIOS / red y audio / almacenamiento).
function renderDriversContenido(){
  if(DRIVERS.cargando)return '<div class="drv-vacio">' + TR("drv_loading") + '</div>';
  if(!DRIVERS.datos)return '<div class="drv-vacio">' + TR("drv_hint") + '</div>';
  if(!DRIVERS.datos.ok)return '<div class="drv-vacio">'+esc(TR("drv_inventory_err")+(DRIVERS.datos.error||TR("error_desconocido")))+"</div>";
  const c=DRIVERS.datos.componentes||{};
  const gpu=c.gpu||[],red=c.red||[],audio=c.audio||[],disk=c.almacenamiento||[];
  let h="";
  if(gpu.length)h+=drvSeccion(TR("drv_gpu"),gpu.map(drvFilaGpu).join(""));
  if(c.placa_bios)h+=drvSeccion(TR("drv_placa_bios"),drvBloquePlacaBios(c.placa_bios));
  if(red.length||audio.length)h+=drvSeccion(TR("drv_red_audio"),red.map(drvFilaRedAudio).join("")+audio.map(drvFilaRedAudio).join(""));
  if(disk.length)h+=drvSeccion(TR("drv_almacenamiento"),disk.map(drvFilaDisco).join(""));
  if(!h)return '<div class="drv-vacio">' + TR("drv_empty_inv") + '</div>';
  const res=DRIVERS.datos.resumen||{};
  const total=Number(res.total)||0;
  const antiguos=Number(res.antiguos)||0;
  h+='<div class="drv-resumen">'+esc(total+TRP("componente_s_inventariado_s",total)+(antiguos?" \u00b7 "+antiguos+TR("con_driver_antiguo_18_meses"):""))+"</div>";
  return h;
}
// Tarjeta completa: cabecera + botón «Analizar hardware», aviso informativo
// discreto y el contenido (se repinta entera con renderTabs(), como el resto).
function renderDriversAuditor(){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="drvTarjeta";
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("drv_title") + '</h2></div>'+
    '<div class="sistema-cab-der"><button class="btn btn-mini" id="btnDriversAnalizar"'+(DRIVERS.cargando?" disabled":"")+">"+(DRIVERS.cargando?TR("drv_analyzing"):TR("drv_analyze"))+"</button></div></div>";
  h+='<div class="drv-aviso">' + TR("drv_note") + '</div>';
  if(DRIVERS.msg)h+='<div class="sistema-estado error">'+esc(DRIVERS.msg)+"</div>";
  h+='<div id="drvContenido" class="drv-contenido">'+renderDriversContenido()+"</div>";
  t.innerHTML=h;
  // Delegación: el botón «Copiar modelo» vive dentro del innerHTML (no tiene
  // nodo propio), así que se enlaza por closest() como el resto de tarjetas.
  t.addEventListener("click",ev=>{
    // v2.0.x: «Soporte oficial»/«Utilidad oficial» -> POST /api/actualizaciones/abrir_url
    // (el backend valida la URL contra la whitelist del catálogo y la abre con
    // el navegador predeterminado; WebView2 no permite <a target="_blank">).
    const ab=ev.target.closest?ev.target.closest("button[data-drv-abrir]"):null;
    if(ab){
      const url=ab.getAttribute("data-drv-abrir")||"";
      if(!/^https:\/\//.test(url))return;
      const txt0=ab.textContent;
      ab.disabled=true; ab.textContent=TR("prog_abriendo");
      api("/api/actualizaciones/abrir_url",{url}).then(()=>{
        ab.disabled=false; ab.textContent=txt0;
      }).catch(err=>{
        ab.disabled=false; ab.textContent=txt0;
        DRIVERS.msg=TR("k")+((err&&err.message)?err.message:err);
        try{ if(TAB==="actualizaciones")renderTabs(); }catch(e){ /* nunca congelar */ }
      });
      return;
    }
    const b=ev.target.closest?ev.target.closest("button[data-drv-copiar]"):null;
    if(!b)return;
    const modelo=b.getAttribute("data-drv-copiar")||"";
    api("/api/copy_clipboard",{texto:modelo}).then(()=>{
      b.textContent=TR("copiado"); b.classList.add("copiado");
      setTimeout(()=>{b.textContent=TR("copiar_modelo");b.classList.remove("copiado");},1200);
    }).catch(()=>{ /* sin portapapeles: el usuario puede copiar a mano */ });
  });
  drvEnlazarBoton(t); // enlaza «Analizar hardware» en el DOM real
  return t;
}
// Consulta el inventario (bajo demanda, desde «Analizar hardware») y repinta.
// Blindada igual que cargarActualizaciones(): guarda de petición duplicada,
// AbortController y finally que SIEMPRE restaura `cargando=false` repintando.
async function cargarDrivers(){
  if(DRIVERS.cargando)return; // ya hay una consulta en curso
  DRIVERS.cargando=true; DRIVERS.msg=null;
  try{
    if(TAB==="actualizaciones")renderTabs();
    try{
      const r=await apiGet("/api/actualizaciones/drivers",DRIVERS_TIMEOUT_MS);
      if(r&&r.ok)DRIVERS.datos=r;
      else{ DRIVERS.datos=null; DRIVERS.msg=TR("k")+((r&&r.error)||TR("drv_inv_err2")); }
    }catch(err){
      if(err&&err.name==="AbortError"){
        DRIVERS.msg=TR("drv_timeout");
      }else{
        DRIVERS.msg=TR("drv_inv_err_hw")+(err&&err.message?err.message:err);
      }
    }
  }finally{
    DRIVERS.cargando=false;
    try{ if(TAB==="actualizaciones")renderTabs(); }
    catch(e){ /* el repintado nunca debe dejar la pestaña congelada */ }
  }
}
// Enlaza el botón «Analizar hardware» de la tarjeta (se busca dentro del
// propio <section> recién construido: todavía NO está insertado en el DOM,
// así que document.getElementById no lo vería).
function drvEnlazarBoton(t){
  const b=t&&t.querySelector?t.querySelector("#btnDriversAnalizar"):null;
  if(b&&!b._drvEnlazado){ b._drvEnlazado=true; b.addEventListener("click",()=>cargarDrivers()); }
}
