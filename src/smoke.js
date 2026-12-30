
(() => {
  function done(ok, data) { window.ipc.postMessage(JSON.stringify({id:0,cmd:'test',args:[ok,data]})); }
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
      if(update.hidden || !update.textContent.includes('9.0.0') || !update.closest('#side')) throw Error('update button missing');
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
      done(true,{duration,ready:el.readyState,peak:nativeLevels.peak,points:nativeLevels.peaks.length,favorites:fav.total,rendered,isolated:true,updates:true});
    } catch(e) { done(false,String(e)); }
  });
})();
