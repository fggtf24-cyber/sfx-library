(() => {
  if (window !== window.top) return;
  const pending = new Map(), listeners = new Map();
  let next = 1;
  function call(cmd, ...args) {
    return new Promise((resolve, reject) => {
      const id = next++;
      const timer = cmd === 'tabJs' ? setTimeout(() => {
        pending.delete(id); reject(new Error('Tab timed out'));
      }, 30000) : null;
      pending.set(id, {resolve, reject, timer});
      window.ipc.postMessage(JSON.stringify({id, cmd, args}));
    });
  }
  window.sfxReply = (id, value, error) => {
    const p = pending.get(id);
    if (!p) return;
    clearTimeout(p.timer);
    pending.delete(id);
    if (error) p.reject(new Error(error)); else p.resolve(value);
  };
  window.sfxEvent = (name, value) => listeners.get(name)?.(value);
  const on = name => fn => listeners.set(name, fn);
  const media = matchMedia('(prefers-color-scheme: dark)');
  let mode = 'system';
  media.addEventListener('change', () => { if (mode === 'system') sfxEvent('themeChanged',media.matches); });
  const isMac = navigator.platform.startsWith('Mac');
  function upload(cmd,d) {
    const bytes = new Uint8Array(d.data);
    const blocks = [];
    for (let i=0; i<bytes.length; i+=24576) blocks.push(btoa(String.fromCharCode(...bytes.subarray(i,i+24576))));
    return call(cmd,{...d,data:blocks.join('')});
  }
  window.api = {
    native: true, isMac, separator: isMac ? '/' : '\\',
    onUpdateState:on('updateState'),checkUpdate:()=>call('checkUpdate'),installUpdate:()=>call('installUpdate'),
    ublock:(...args)=>call('ublock',...args), extensions:()=>call('extensions'),
    addExtension:()=>call('addExtension'),removeExtension:path=>call('removeExtension',path),
    onScan: on('scan'), onUsed: on('used'), onUpdate: on('update'), onThemeChanged: on('themeChanged'),
    onLibsChanged: on('libsChanged'), onPremiereSwapped: on('premiereSwapped'), onWebMedia: on('webMedia'),
    theme: async m => {mode = m; return mode === 'system' ? media.matches : m === 'dark';},
    version: async () => '__VERSION__',
    drag: opts => call('drag',{...opts,minimize:document.querySelector('#minDrag').checked,stay:document.querySelector('#stayMin').checked}),
    saveTemp: d => upload('saveTemp',d), saveRecording: d => upload('saveRecording',d),
    site: key => ({
      getWebContentsId: () => key,
      setAudioMuted: mute => call('muteSite',key,mute),
      loadURL: url => call('navigate',key,url),
      remove: () => call('closeSite',key)
    }),
    openLogin: async d => {
      const key = 'login';
      await call('navigate',key,d.url);
      let seenOut = false;
      try {
        for (;;) {
          await new Promise(r=>setTimeout(r,1200));
          const state = await call('tabJs',key,'location.hostname.endsWith('+JSON.stringify(d.host)+') && document.readyState === "complete" ? ('+d.check+') : null');
          if (state === false) seenOut=true;
          if (seenOut && state === true) return true;
        }
      } catch { return false; }
      finally { await call('closeSite',key); }
    },
  };
  for (const name of ['libs','addLib','removeLib','rescan','search','dirs','fav','played','saveMeta','reveal','setZoom','premiereStatus','installPremiere','recDefault','favDefault','markFav','soundByPath','pickRecDir','openPath','tabJs','analyze']) api[name]=(...args)=>call(name,...args);
  window.addEventListener('unhandledrejection', e => {
    if (typeof toast === 'function') toast(e.reason?.message || String(e.reason),5000);
  });
  document.addEventListener('DOMContentLoaded',()=>{
    on('dragError')(msg => toast(msg, 4000));
    call('rescan');
  });
})();
