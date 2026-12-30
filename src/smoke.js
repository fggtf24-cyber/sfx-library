
(() => {
  function done(ok, data) { window.ipc.postMessage(JSON.stringify({id:0,cmd:'test',args:[ok,data]})); }
  async function checkSelection() {
    const audio=ws.getMediaElement();
    audio.muted=true;
    setLoop(false);
    const wrapper=ws.getWrapper();
    const rect=wrapper.getBoundingClientRect();
    const mouse=(node,type,fraction)=>node.dispatchEvent(new MouseEvent(type,{
      bubbles:true, composed:true, cancelable:true,
      clientX:rect.left+fraction*rect.width, clientY:rect.top+rect.height/2
    }));
    const space=()=>document.body.dispatchEvent(new KeyboardEvent('keydown',{key:' ',code:'Space',bubbles:true,cancelable:true}));
    const drag=async (target,from,to)=>{
      for (const [type,x] of [['pointerdown',from],['pointermove',to],['pointerup',to]]) {
        target.dispatchEvent(new PointerEvent(type,{bubbles:true,composed:true,cancelable:true,pointerType:'mouse',
          pointerId:12,button:0,buttons:type==='pointerup'?0:1,clientX:rect.left+x*rect.width,clientY:rect.top+rect.height/2}));
      }
      await new Promise(r=>setTimeout(r,40));
    };
    await drag(wrapper,0.1,0.8);
    const selection=region;
    if(!selection || Math.abs(selection.start-0.1)>0.01 || Math.abs(selection.end-0.8)>0.02)throw Error('draw selection '+[selection?.start,selection?.end]);
    const grip=selection.element.lastElementChild;
    for(let i=0;i<30&&!grip.isConnected;i++)await new Promise(r=>setTimeout(r,20));
    if(!grip.isConnected)throw Error('selection missing from waveform '+rect.width);
    await drag(selection.element.querySelector('[part~="region-handle-right"]'),0.8,0.9);
    const {start,end}=selection;
    if(Math.abs(end-0.9)>0.02 || Math.abs(start-0.1)>0.01)throw Error('resize selection '+[start,end]);
    if(!grip.draggable || getComputedStyle(grip).cursor!=='grab')throw Error('selection cursor');
    const originalPlay=ws.play, originalDrag=api.drag;
    const plays=[];
    let payload;
    ws.play=function(...args){plays.push(args);return originalPlay.apply(this,args)};
    api.drag=args=>{payload=args};
    try {
      mouse(grip,'click',0.35);
      if(plays.length!==1 || plays[0][0]!==start || plays[0][1]!==end)throw Error('click should play selection');
      for(let i=0;i<50&&!ws.isPlaying();i++)await new Promise(r=>setTimeout(r,20));
      if(!ws.isPlaying())throw Error('audio did not start');
      mouse(grip,'click',0.55);
      if(plays.length!==2 || plays[1][0]!==start || plays[1][1]!==end)throw Error('click should restart selection');
      space();
      if(ws.isPlaying())throw Error('pause');
      space();
      if(plays[2][0]!==start || plays[2][1]!==end)throw Error('space should restart selection');
      ws.pause();
      mouse(grip,'dragstart',0.45);
      if(region!==selection || payload?.start!==start || payload?.end!==end)throw Error('drag clip bounds');
      mouse(grip,'dblclick',0.45);
      if(region || regionMem.has(cur.id))throw Error('clear selection '+[grip.isConnected,!!region,regionMem.has(cur.id)]);
      selectAll();
      mouse(region.element.lastElementChild,'click',0.65);
      if(plays[3][0]!==0 || plays[3][1]!==1)throw Error('play full selection');
      dragCur();
      if(payload.start!==undefined || payload.paths[0]!==cur.path)throw Error('drag original');
    } finally {
      ws.play=originalPlay; api.drag=originalDrag;
      clearSel(); ws.stop();
    }
  }
  window.addEventListener('error',e=>done(false,e.message+' '+e.lineno));
  document.addEventListener('DOMContentLoaded',async()=>{
    try {
      for(let i=0;i<100 && rows.length!==1000;i++)await new Promise(r=>setTimeout(r,80));
      const rendered=document.querySelectorAll('#rows tr[data-i]').length;
      if(rows.length!==1000||rendered>=100)throw Error('virtual list '+rows.length+' '+rendered);
      tableWrap.scrollTop=tableWrap.scrollHeight; renderWindow();
      if (!document.querySelector('#rows tr[data-i="999"]')) throw Error('missing last row');
      tableWrap.scrollTop=0; renderWindow();
      const row=document.querySelector('#rows tr[data-i="0"]');
      if(!row)throw Error('Missing result: '+document.body.innerText.slice(0,400));
      document.querySelector('#auto').checked=false;
      row.click();
      for(let i=0;i<100 && (!ws.getDuration()||ws.getMediaElement().readyState<1);i++)await new Promise(r=>setTimeout(r,80));
      const duration=ws.getDuration(), el=ws.getMediaElement();
      if(duration!==1||el.readyState<1)throw Error('audio '+duration+' '+el.readyState+' '+el.error?.message+' '+el.src+' '+document.querySelector('#curName').textContent);
      await checkSelection();
      const {rows:[f]}=await api.search({q:'rain roof'});
      await api.fav(f.id,1);
      const fav=await api.search({fav:true});
      const errors=await api.saveMeta([f.id],{description:'Дождь & <roof>'},true);
      if(fav.total!==1||errors.length)throw Error('metadata or fav');
      const temp = await api.saveTemp({name:'Test',data:encodeWav([new Float32Array(48000)],48000)});
      if (!temp.endsWith('.wav')) throw Error('temporary audio');
      if(!document.getElementById('updateState').textContent || document.getElementById('rustUpdates').hidden) throw Error('update check missing');
      sfxEvent('updateState',{state:'ready',version:'9.0.0'});
      const update=document.getElementById('updateBtn');
      const bar=update.closest('#titlebar');
      if(!bar || bar.offsetHeight<30 || !bar.querySelector('.logo svg') || !bar.querySelector('#ver').textContent.includes(await api.version()))throw Error('title bar missing');
      if(!api.isMac && bar.querySelectorAll('.caption-controls button').length!==3)throw Error('window controls');
      if(update.hidden || !update.textContent.includes('9.0.0') || !update.offsetWidth) throw Error('update button missing');
      await api.checkUpdate();
      if(!update.hidden) throw Error('update state reset');
      await api.ublock(false);
      if(await api.ublock() || (await api.extensions()).length!==1) throw Error('site settings');
      await api.ublock(true);
      const site = api.site('freesound');
      await site.setAudioMuted(true);
      const [extension]=await api.extensions();
      if(extension.error)throw Error(extension.error);
      await new Promise(r=>setTimeout(r,400));
      const tab = await api.tabJs('freesound','Promise.resolve(typeof window.api)');
      if(tab!=='undefined') throw Error('remote webview isolation');
      await site.remove();
      await api.removeExtension(extension.path);
      if((await api.extensions()).length)throw Error('remove extension');
      await site.setAudioMuted(true);
      await site.remove();
      await new Promise(r=>setTimeout(r,1500));
      done(true,{duration,ready:el.readyState,peak:nativeLevels.peak,points:nativeLevels.peaks.length,favorites:fav.total,rendered,isolated:true,updates:true,selection:true,classicTitle:bar.offsetHeight});
    } catch(e) { done(false,String(e)); }
  });
})();
