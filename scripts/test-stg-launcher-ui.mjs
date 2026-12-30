const base = 'http://127.0.0.1:' + process.argv[2];
const deadline = Date.now() + 20000;
let target, snapshot;
while (Date.now() < deadline) {
  try {
    const targets = await (await fetch(base + '/json/list', { signal: AbortSignal.timeout(1000) })).json();
    target = targets.find(t => t.type === 'page' && t.webSocketDebuggerUrl);
    if (target) {
      snapshot = await new Promise((resolve, reject) => {
        const ws = new WebSocket(target.webSocketDebuggerUrl);
        const timer = setTimeout(() => { ws.close(); reject(Error('CDP timeout')); }, 2000);
        ws.onopen = () => ws.send(JSON.stringify({id: 1, method: 'Runtime.evaluate', params: {
          expression: 'JSON.stringify({href:location.href,title:document.title,text:document.body?.innerText.slice(0,800),tabs:document.querySelectorAll("#app nav [role=tab]").length,scripts:[...document.scripts].map(s=>s.src),size:[innerWidth,innerHeight],nav:performance.getEntriesByType("navigation")[0]?.name})',
          returnByValue: true}}));
        ws.onmessage = ({ data }) => {
          const message = JSON.parse(data);
          if (message.id !== 1) return;
          clearTimeout(timer);
          ws.close();
          try { resolve(JSON.parse(message.result.result.value)); } catch (error) { reject(error); }
        };
        ws.onerror = () => { clearTimeout(timer); reject(Error('CDP connection failed')); };
      });
      if (snapshot.tabs > 0 || snapshot.text?.includes('ERR_FILE_NOT_FOUND')) break;
    }
  } catch {}
  await new Promise(r => setTimeout(r, 350));
}
console.log(JSON.stringify({url:target?.url, ...snapshot}, null, 2));
if (target?.url !== 'http://tauri.localhost/' || snapshot?.href !== target.url ||
    !snapshot?.scripts?.some(s => s.startsWith(target.url + 'assets/')) ||
    !(snapshot.tabs > 0) || !/StG Engine/i.test(snapshot.title) || /ERR_FILE_NOT_FOUND/.test(snapshot.text)) {
  process.exitCode = 1;
}