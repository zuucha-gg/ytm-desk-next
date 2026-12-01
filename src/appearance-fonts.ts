export type LocalFont = {id:string;name:string;bytes:ArrayBuffer};
const loaded = new Map<string,FontFace>();

function openFonts():Promise<IDBDatabase> {
  return new Promise((resolve,reject)=>{
    const request=indexedDB.open('next-appearance-fonts',1);
    request.onupgradeneeded=()=>{request.result.createObjectStore('fonts',{keyPath:'id'});};
    request.onsuccess=()=>resolve(request.result);
    request.onerror=()=>reject(request.error);
  });
}

async function storage<T>(mode:IDBTransactionMode, action:(store:IDBObjectStore)=>IDBRequest<T>) {
  const db=await openFonts();
  try {
    return await new Promise<T>((resolve,reject)=>{
      const transaction=db.transaction('fonts',mode);
      const request=action(transaction.objectStore('fonts'));
      transaction.oncomplete=()=>resolve(request.result);
      transaction.onerror=()=>reject(transaction.error);
      transaction.onabort=()=>reject(transaction.error);
    });
  } finally { db.close(); }
}

async function register(font:LocalFont) {
  if (loaded.has(font.id)) return;
  const face=await new FontFace(font.id,font.bytes).load();
  document.fonts.add(face);
  loaded.set(font.id,face);
}

export async function restoreFonts() {
  const fonts=await storage<LocalFont[]>('readonly',store=>store.getAll());
  const results=await Promise.allSettled(fonts.map(register));
  return fonts.filter((_,index)=>results[index].status==='fulfilled').map(({id,name})=>({id,name}));
}

export async function addFont(file:File) {
  if (!/\.(ttf|otf|woff2?)$/i.test(file.name) || file.size>12*1024*1024) throw Error('请选择 12 MB 以下的字体文件');
  const font:LocalFont={id:`local-${crypto.randomUUID()}`,name:file.name.replace(/\.[^.]*$/,'').slice(0,90),bytes:await file.arrayBuffer()};
  await register(font);
  try { await storage('readwrite',store=>store.put(font)); }
  catch (error) { const face=loaded.get(font.id); if (face) document.fonts.delete(face); loaded.delete(font.id); throw error; }
  return {id:font.id,name:font.name};
}

export async function removeFont(id:string) {
  await storage('readwrite',store=>store.delete(id));
  const face=loaded.get(id);
  if (face) document.fonts.delete(face);
  loaded.delete(id);
}
