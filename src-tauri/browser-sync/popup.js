document.querySelector('#sync').onclick = async event => {
  const button = event.currentTarget, status = document.querySelector('#status');
  button.disabled = true;
  const base = 'http://127.0.0.1:38746';
  try {
    const session = await fetch(base+'/session',{method:'POST',headers:{'Content-Type':'application/json'},body:'{}'});
    if(!session.ok) throw Error('请先在桌面端开启同步。');
    const {token, playlist} = await session.json();
    const [tab] = await chrome.tabs.query({active:true,currentWindow:true});
    const [reply] = await chrome.scripting.executeScript({target:{tabId:tab.id},func:collect,args:[playlist]});
    if (!reply.result?.length) throw Error('未找到项目。请确认已登录，等待页面加载；同步更多内容前可先向下滚动。');
    const r = await fetch(base+'/library',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({token,items:reply.result})});
    if (!r.ok) throw Error('桌面端未接受本次同步，请重新发起。');
    status.textContent='已同步 '+reply.result.length+' 项，可以返回 YTM Desk。';
  } catch(error) {status.textContent=error instanceof TypeError?'请在桌面端「账号」点击浏览器同步，再试一次。':String(error.message||error);}
  finally {button.disabled=false;}
};
