use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use keyring::{Entry, Error};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager};
use url::Url;

const SCOPE: &str = "https://www.googleapis.com/auth/youtube";
static ACCOUNT: Mutex<()> = Mutex::new(());

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountProfile {
    pub name: String,
    pub avatar: String,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredAccount {
    pub id: String,
    pub name: String,
    pub avatar: String,
    pub handle: String,
    pub is_brand: bool,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountStore {
    pub active_id: Option<String>,
    pub accounts: Vec<StoredAccount>,
}

fn accounts_store_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_local_data_dir()
        .ok()
        .map(|d| d.join("google-accounts.json"))
}

fn load_account_store(app: &AppHandle) -> AccountStore {
    let mut store = accounts_store_path(app)
        .and_then(|p| fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<AccountStore>(&b).ok())
        .unwrap_or_default();
    if store.accounts.is_empty() && read("refresh").ok().flatten().is_some() {
        let profile = load_profile(app);
        let id = "default".to_owned();
        if let Ok(Some(rf)) = read("refresh") {
            let _ = self::store(&format!("refresh:{id}"), &rf);
        }
        store.accounts.push(StoredAccount {
            id: id.clone(),
            name: if profile.name.is_empty() { "Google 账号".into() } else { profile.name },
            avatar: profile.avatar,
            handle: String::new(),
            is_brand: false,
        });
        store.active_id = Some(id);
        let _ = save_account_store(app, &store);
    }
    store
}

fn save_account_store(app: &AppHandle, store: &AccountStore) -> Result<(), String> {
    let Some(p) = accounts_store_path(app) else {
        return Ok(());
    };
    let bytes = serde_json::to_vec(store).map_err(|_| "保存账号列表失败".to_string())?;
    crate::resume::write(&p, &bytes)
}

fn profile_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_local_data_dir()
        .ok()
        .map(|d| d.join("account-profile.json"))
}

fn clean_profile_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let lower = trimmed.to_lowercase();
    let generic = [
        "打开头像菜单",
        "開啟頭像選單",
        "个人资料",
        "個人資料",
        "账户菜单",
        "帳戶選單",
        "账号菜单",
        "帳號選單",
        "头像",
        "頭像",
        "菜单",
        "選單",
        "settings",
        "account menu",
        "profile menu",
        "open avatar menu",
        "google 账号",
        "google 帳號",
        "youtube music",
    ];
    if generic.iter().any(|g| lower == *g || lower.contains("头像菜单") || lower.contains("頭像選單")) {
        return String::new();
    }
    trimmed.to_owned()
}

pub(crate) fn load_profile(app: &AppHandle) -> AccountProfile {
    let mut profile = profile_path(app)
        .and_then(|p| fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<AccountProfile>(&b).ok())
        .unwrap_or_default();
    profile.name = clean_profile_name(&profile.name);
    profile
}

pub(crate) fn save_profile(app: &AppHandle, name: &str, avatar: &str) -> AccountProfile {
    let clean_name = clean_profile_name(name);
    let clean_avatar = avatar.trim().to_owned();
    let current = load_profile(app);
    let next = AccountProfile {
        name: if !clean_name.is_empty() { clean_name } else { clean_profile_name(&current.name) },
        avatar: if !clean_avatar.is_empty() { clean_avatar } else { current.avatar },
    };
    if let Some(p) = profile_path(app) {
        if let Ok(bytes) = serde_json::to_vec(&next) {
            let _ = crate::resume::write(&p, &bytes);
        }
    }
    let _ = app.emit("account-profile-updated", next.clone());
    next
}

fn fetch_google_channel_details(access_token: &str) -> Option<StoredAccount> {
    let mut res = agent()
        .get("https://www.googleapis.com/youtube/v3/channels?part=snippet&mine=true")
        .header("Authorization", format!("Bearer {access_token}"))
        .call()
        .ok()?;
    if !res.status().is_success() {
        return None;
    }
    let json: Value = res.body_mut().read_json().ok()?;
    let item = json["items"].as_array()?.first()?;
    let snippet = item.get("snippet")?;
    let id = item["id"].as_str().unwrap_or("default").trim().to_owned();
    let name = clean_profile_name(snippet["title"].as_str().unwrap_or_default());
    let handle = snippet["customUrl"].as_str().unwrap_or_default().trim().to_owned();
    let avatar = snippet
        .pointer("/thumbnails/high/url")
        .or_else(|| snippet.pointer("/thumbnails/medium/url"))
        .or_else(|| snippet.pointer("/thumbnails/default/url"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned();
    if name.is_empty() && avatar.is_empty() {
        return None;
    }
    Some(StoredAccount {
        id: if id.is_empty() { "default".into() } else { id },
        name,
        avatar,
        handle: handle.clone(),
        is_brand: !handle.is_empty(),
    })
}

fn fetch_google_channel_profile(access_token: &str) -> Option<(String, String)> {
    let details = fetch_google_channel_details(access_token)?;
    Some((details.name, details.avatar))
}

#[derive(Deserialize, Serialize)]
struct Client {
    client_id: String,
    client_secret: String,
}
#[derive(Serialize)]
pub struct Status {
    configured: bool,
    connected: bool,
}

fn vault(name: &str) -> Result<Entry, String> {
    Entry::new("app.ytmdesk.desktop.next.google", name)
        .map_err(|_| "无法打开 Windows 凭据管理器".into())
}
fn read(name: &str) -> Result<Option<String>, String> {
    match vault(name)?.get_password() {
        Ok(v) => Ok(Some(v)),
        Err(Error::NoEntry) => Ok(None),
        Err(_) => Err("无法读取 Windows 凭据".into()),
    }
}
fn remove(name: &str) -> Result<(), String> {
    match vault(name)?.delete_credential() {
        Ok(()) | Err(Error::NoEntry) => Ok(()),
        Err(_) => Err("无法清除本机授权".into()),
    }
}
fn store(name: &str, v: &str) -> Result<(), String> {
    vault(name)?
        .set_password(v)
        .map_err(|_| "Windows 凭据保存失败".into())
}
#[tauri::command]
pub async fn google_status() -> Result<Status, String> {
    tauri::async_runtime::spawn_blocking(move || {
        Ok(Status {
            configured: read("client")?.is_some(),
            connected: read("refresh")?.is_some(),
        })
    })
    .await
    .map_err(|_| "读取 Google 账号状态失败".to_string())?
}

#[tauri::command]
pub async fn google_import(path: PathBuf) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = ACCOUNT.try_lock().map_err(|_| "账号操作正在进行")?;
        let file = std::fs::File::open(path).map_err(|_| "无法读取所选文件")?;
        let data: Value =
            serde_json::from_reader(file.take(32768)).map_err(|_| "请选择 Google 桌面客户端 JSON")?;
        let client: Client = serde_json::from_value(data["installed"].clone())
            .map_err(|_| "请选择应用类型为桌面应用的客户端 JSON")?;
        if !client.client_id.ends_with(".apps.googleusercontent.com")
            || client.client_secret.trim().is_empty()
        {
            return Err("客户端配置不完整".into());
        }
        let serialized = serde_json::to_string(&client).map_err(|_| "配置格式无效")?;
        if read("client")?.as_deref() != Some(&serialized) {
            remove("refresh")?;
            store("client", &serialized)?;
        }
        Ok(())
    })
    .await
    .map_err(|_| "导入客户端配置中断".to_string())?
}
fn client() -> Result<Client, String> {
    serde_json::from_str(&read("client")?.ok_or("请先导入桌面客户端 JSON")?)
        .map_err(|_| "请重新导入客户端配置".into())
}

fn random() -> String {
    let mut v = Vec::new();
    for _ in 0..2 {
        v.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    }
    URL_SAFE_NO_PAD.encode(v)
}
fn challenge(s: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(s.as_bytes()))
}

fn callback(target: &str, state: &str) -> Option<Result<String, String>> {
    if !target.starts_with("/oauth2/callback?") {
        return None;
    }
    let url = Url::parse(&format!("http://127.0.0.1{target}")).ok()?;
    let get = |k: &str| {
        url.query_pairs()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.into_owned())
    };
    if get("state").as_deref() != Some(state) {
        return None;
    }
    Some(
        get("code")
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "授权已取消或未获批准".into()),
    )
}

fn receive(stream: &mut TcpStream, state: &str) -> Option<Result<String, String>> {
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut request = Vec::new();
    let mut buf = [0u8; 1024];
    let start = Instant::now();
    while !request.contains(&b'\n')
        && request.len() < 8192
        && start.elapsed() < Duration::from_secs(2)
    {
        let count = stream.read(&mut buf).ok()?;
        if count == 0 {
            return None;
        }
        request.extend_from_slice(&buf[..count]);
    }
    let first = std::str::from_utf8(&request).ok()?.lines().next()?;
    let mut parts = first.split_ascii_whitespace();
    let result = if parts.next() == Some("GET") {
        callback(parts.next()?, state)
    } else {
        None
    };
    let (status, msg) = match &result {
        Some(Ok(_)) => ("200 OK", "Authorization received. Return to YTM Desk."),
        Some(Err(_)) => ("200 OK", "Authorization cancelled. Return to YTM Desk."),
        None => ("400 Bad Request", "Invalid callback."),
    };
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{msg}",
        msg.len()
    );
    result
}
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .build()
        .into()
}
fn token(form: &[(&str, &str)]) -> Result<Value, String> {
    let mut response = agent()
        .post("https://oauth2.googleapis.com/token")
        .send_form(form.iter().copied())
        .map_err(|_| "无法连接 Google 授权服务")?;
    let status = response.status();
    let data: Value = response
        .body_mut()
        .read_json()
        .map_err(|_| "Google 授权响应无效")?;
    if !status.is_success() {
        return Err(match data["error"].as_str() {
            Some("invalid_grant") => "授权失效，请重新登录",
            Some("invalid_client") => "Google 拒绝了客户端配置，请重新导入",
            _ => "Google 未接受授权请求",
        }
        .into());
    }
    Ok(data)
}

#[tauri::command]
pub async fn google_login(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = ACCOUNT.try_lock().map_err(|_| "已有账号操作正在进行")?;
        let client = client()?;
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|_| "无法启动本机授权回调")?;
        listener
            .set_nonblocking(true)
            .map_err(|_| "回调初始化失败")?;
        let redirect = format!(
            "http://{}/oauth2/callback",
            listener.local_addr().map_err(|_| "回调初始化失败")?
        );
        let state = random();
        let verifier = random();
        let mut url = Url::parse("https://accounts.google.com/o/oauth2/v2/auth").unwrap();
        url.query_pairs_mut().extend_pairs([
            ("client_id", client.client_id.as_str()),
            ("redirect_uri", &redirect),
            ("response_type", "code"),
            ("scope", SCOPE),
            ("state", &state),
            ("code_challenge", &challenge(&verifier)),
            ("code_challenge_method", "S256"),
            ("access_type", "offline"),
            ("prompt", "select_account consent"),
        ]);
        open::that(url.as_str()).map_err(|_| "无法打开默认浏览器")?;
        let deadline = Instant::now() + Duration::from_secs(180);
        let code = loop {
            if Instant::now() > deadline {
                return Err("等待浏览器授权超时，请重新登录".into());
            }
            match listener.accept() {
                Ok((mut stream, _)) => {
                    if let Some(result) = receive(&mut stream, &state) {
                        break result?;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(100))
                }
                Err(_) => return Err("本机授权回调中断".into()),
            }
        };
        let data = token(&[
            ("grant_type", "authorization_code"),
            ("client_id", &client.client_id),
            ("client_secret", &client.client_secret),
            ("code", &code),
            ("code_verifier", &verifier),
            ("redirect_uri", &redirect),
        ])?;
        if !data["scope"]
            .as_str()
            .unwrap_or("")
            .split_whitespace()
            .any(|s| s == SCOPE)
        {
            return Err("请在 Google 授权页允许读取 YouTube 账号".into());
        }
        let refresh_tok = data["refresh_token"]
            .as_str()
            .ok_or("未收到离线授权，请重新登录")?;
        store("refresh", refresh_tok)?;
        let channel = data["access_token"]
            .as_str()
            .and_then(fetch_google_channel_details)
            .unwrap_or_else(|| StoredAccount {
                id: "default".into(),
                name: "Google 账号".into(),
                avatar: String::new(),
                handle: String::new(),
                is_brand: false,
            });
        let _ = store(&format!("refresh:{}", channel.id), refresh_tok);
        let mut store_data = load_account_store(&app);
        store_data.accounts.retain(|a| a.id != channel.id);
        store_data.accounts.push(channel.clone());
        store_data.active_id = Some(channel.id.clone());
        let _ = save_account_store(&app, &store_data);
        let _ = save_profile(&app, &channel.name, &channel.avatar);
        Ok(())
    })
    .await
    .map_err(|_| "登录任务中断".to_string())?
}

#[tauri::command]
pub async fn google_accounts(app: AppHandle) -> Result<AccountStore, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = ACCOUNT.try_lock().map_err(|_| "账号操作正在进行")?;
        Ok(load_account_store(&app))
    })
    .await
    .map_err(|_| "读取账号列表中断".to_string())?
}

#[tauri::command]
pub async fn google_switch_account(app: AppHandle, id: String) -> Result<AccountProfile, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = ACCOUNT.try_lock().map_err(|_| "账号操作正在进行")?;
        let mut store_data = load_account_store(&app);
        let target = store_data
            .accounts
            .iter()
            .find(|a| a.id == id)
            .cloned()
            .ok_or("找不到指定的已保存账号")?;
        let refresh_tok = read(&format!("refresh:{}", target.id))?
            .ok_or("该账号凭据已过期，请重新登录")?;
        store("refresh", &refresh_tok)?;
        store_data.active_id = Some(target.id.clone());
        save_account_store(&app, &store_data)?;
        Ok(save_profile(&app, &target.name, &target.avatar))
    })
    .await
    .map_err(|_| "切换账号中断".to_string())?
}

#[tauri::command]
pub async fn google_logout(app: AppHandle, id: Option<String>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = ACCOUNT.try_lock().map_err(|_| "账号操作正在进行")?;
        let mut store_data = load_account_store(&app);
        let target_id = id.or_else(|| store_data.active_id.clone());
        if let Some(tid) = target_id {
            let _ = remove(&format!("refresh:{tid}"));
            store_data.accounts.retain(|a| a.id != tid);
            if store_data.active_id.as_deref() == Some(tid.as_str()) {
                store_data.active_id = store_data.accounts.first().map(|a| a.id.clone());
            }
        } else {
            store_data.accounts.clear();
            store_data.active_id = None;
        }
        let _ = save_account_store(&app, &store_data);
        crate::potoken::clear_session(&app);
        if let Some(next_id) = store_data.active_id.as_ref() {
            if let Some(next_acc) = store_data.accounts.iter().find(|a| &a.id == next_id) {
                if let Ok(Some(rf)) = read(&format!("refresh:{next_id}")) {
                    let _ = store("refresh", &rf);
                    let _ = save_profile(&app, &next_acc.name, &next_acc.avatar);
                    return Ok(());
                }
            }
        }
        if let Some(p) = profile_path(&app) {
            let _ = fs::remove_file(p);
        }
        let _ = app.emit("account-profile-updated", AccountProfile::default());
        remove("refresh")
    })
    .await
    .map_err(|_| "退出账号中断".to_string())?
}

#[tauri::command]
pub async fn account_profile(app: AppHandle, refresh: Option<bool>) -> Result<AccountProfile, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let existing = load_profile(&app);
        let need_refresh = refresh.unwrap_or(false) || existing.avatar.is_empty();
        if need_refresh {
            if let (Ok(c), Ok(Some(rf))) = (client(), read("refresh")) {
                if let Ok(tok) = token(&[
                    ("grant_type", "refresh_token"),
                    ("client_id", &c.client_id),
                    ("client_secret", &c.client_secret),
                    ("refresh_token", &rf),
                ]) {
                    if let Some(at) = tok["access_token"].as_str() {
                        if let Some((name, avatar)) = fetch_google_channel_profile(at) {
                            return save_profile(&app, &name, &avatar);
                        }
                    }
                }
            }
        }
        existing
    })
    .await
    .map_err(|e| e.to_string())
}

#[derive(Serialize)]
pub struct LibraryPage {
    items: Vec<LibraryItem>,
    next: Option<String>,
}
#[derive(Serialize)]
pub struct LibraryItem {
    id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    item_id: String,
    title: String,
    detail: String,
    cover: String,
}

#[tauri::command]
pub async fn google_library(
    app: AppHandle,
    playlist: Option<String>,
    page: Option<String>,
) -> Result<LibraryPage, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let client = client()?;
        let refresh = read("refresh")?.ok_or("请先登录 Google")?;
        let data = token(&[
            ("grant_type", "refresh_token"),
            ("client_id", &client.client_id),
            ("client_secret", &client.client_secret),
            ("refresh_token", &refresh),
        ])?;
        let access_token = data["access_token"].as_str().ok_or("未获得访问授权")?;
        if load_profile(&app).avatar.is_empty() {
            if let Some((name, avatar)) = fetch_google_channel_profile(access_token) {
                let _ = save_profile(&app, &name, &avatar);
            }
        }
        let path = if playlist.is_some() {
            "playlistItems"
        } else {
            "playlists"
        };
        let mut url = Url::parse(&format!("https://www.googleapis.com/youtube/v3/{path}")).unwrap();
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("part", "snippet")
                .append_pair("maxResults", "50");
            if let Some(id) = &playlist {
                q.append_pair("playlistId", id);
            } else {
                q.append_pair("mine", "true");
            }
            if let Some(page) = page {
                q.append_pair("pageToken", &page);
            }
        }
        let mut res = agent()
            .get(url.as_str())
            .header("Authorization", format!("Bearer {access_token}"))
            .call()
            .map_err(|_| "无法连接 YouTube 音乐库")?;
        let status = res.status();
        let json: Value = res.body_mut().read_json().map_err(|_| "音乐库响应无效")?;
        if !status.is_success() {
            return Err(format!(
                "音乐库请求失败（{} · {}）",
                status.as_u16(),
                json.pointer("/error/errors/0/reason")
                    .and_then(Value::as_str)
                    .unwrap_or("请检查 YouTube Data API 配置")
            ));
        }
        let items = json["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| {
                let s = &i["snippet"];
                let id = if playlist.is_some() {
                    s.pointer("/resourceId/videoId")?
                } else {
                    &i["id"]
                }
                .as_str()?;
                Some(LibraryItem {
                    id: id.into(),
                    item_id: if playlist.is_some() {
                        i["id"].as_str().unwrap_or("").into()
                    } else {
                        String::new()
                    },
                    title: s["title"].as_str()?.into(),
                    detail: s["videoOwnerChannelTitle"]
                        .as_str()
                        .or_else(|| s["channelTitle"].as_str())
                        .unwrap_or("")
                        .into(),
                    cover: s
                        .pointer("/thumbnails/maxres/url")
                        .or_else(|| s.pointer("/thumbnails/standard/url"))
                        .or_else(|| s.pointer("/thumbnails/high/url"))
                        .or_else(|| s.pointer("/thumbnails/medium/url"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .into(),
                })
            })
            .collect();
        Ok(LibraryPage {
            items,
            next: json["nextPageToken"].as_str().map(String::from),
        })
    })
    .await
    .map_err(|_| "读取音乐库的任务中断".to_string())?
}

fn youtube_access_token() -> Result<String, String> {
    let client = client()?;
    let refresh = read("refresh")?.ok_or("请先登录 Google")?;
    let data = token(&[
        ("grant_type", "refresh_token"),
        ("client_id", &client.client_id),
        ("client_secret", &client.client_secret),
        ("refresh_token", &refresh),
    ])?;
    data["access_token"]
        .as_str()
        .map(String::from)
        .ok_or_else(|| "未获得访问授权".to_string())
}

fn youtube_api_call(method: &str, url: &str, body: Option<Value>) -> Result<Value, String> {
    let access_token = youtube_access_token()?;
    let agent = agent();
    let res = match (method, body) {
        ("POST", Some(payload)) => agent
            .post(url)
            .header("Authorization", format!("Bearer {access_token}"))
            .header("Content-Type", "application/json")
            .send_json(&payload),
        ("PUT", Some(payload)) => agent
            .put(url)
            .header("Authorization", format!("Bearer {access_token}"))
            .header("Content-Type", "application/json")
            .send_json(&payload),
        ("DELETE", _) => agent
            .delete(url)
            .header("Authorization", format!("Bearer {access_token}"))
            .call(),
        _ => agent
            .get(url)
            .header("Authorization", format!("Bearer {access_token}"))
            .call(),
    }
    .map_err(|_| "无法连接 YouTube 音乐库".to_string())?;
    let status = res.status();
    let mut res = res;
    let text = res.body_mut().read_to_string().unwrap_or_default();
    let json: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if !status.is_success() {
        let reason = json
            .pointer("/error/errors/0/reason")
            .and_then(Value::as_str)
            .unwrap_or("");
        if status.as_u16() == 403 || reason == "insufficientPermissions" {
            return Err("当前登录授权为只读权限，请在「账号」中重新登录以启用歌单编辑".into());
        }
        let msg = json
            .pointer("/error/message")
            .and_then(Value::as_str)
            .unwrap_or("歌单操作失败");
        return Err(format!("{msg}（{}）", status.as_u16()));
    }
    Ok(json)
}

#[tauri::command]
pub async fn cloud_playlist_create(
    title: String,
    description: Option<String>,
) -> Result<LibraryItem, String> {
    let title = title.trim().to_owned();
    if title.is_empty() || title.chars().count() > 150 {
        return Err("歌单名称无效".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let json = youtube_api_call(
            "POST",
            "https://www.googleapis.com/youtube/v3/playlists?part=snippet,status",
            Some(serde_json::json!({
                "snippet": {
                    "title": title,
                    "description": description.unwrap_or_default(),
                },
                "status": { "privacyStatus": "private" }
            })),
        )?;
        Ok(LibraryItem {
            id: json["id"].as_str().unwrap_or("").into(),
            item_id: String::new(),
            title: json.pointer("/snippet/title").and_then(Value::as_str).unwrap_or(&title).into(),
            detail: json.pointer("/snippet/channelTitle").and_then(Value::as_str).unwrap_or("").into(),
            cover: String::new(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn cloud_playlist_rename(playlist_id: String, title: String) -> Result<(), String> {
    let title = title.trim().to_owned();
    if !crate::browser_sync::valid(&playlist_id) || title.is_empty() || title.chars().count() > 150 {
        return Err("无效的歌单或名称".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let _ = youtube_api_call(
            "PUT",
            "https://www.googleapis.com/youtube/v3/playlists?part=snippet",
            Some(serde_json::json!({
                "id": playlist_id,
                "snippet": { "title": title }
            })),
        )?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn cloud_playlist_delete(playlist_id: String) -> Result<(), String> {
    if !crate::browser_sync::valid(&playlist_id) {
        return Err("无效的歌单".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let mut url = Url::parse("https://www.googleapis.com/youtube/v3/playlists").unwrap();
        url.query_pairs_mut().append_pair("id", &playlist_id);
        let _ = youtube_api_call("DELETE", url.as_str(), None)?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn cloud_playlist_add_item(playlist_id: String, video_id: String) -> Result<(), String> {
    if !crate::browser_sync::valid(&playlist_id) || !crate::catalog::valid_id(&video_id) {
        return Err("无效的歌单或歌曲".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let _ = youtube_api_call(
            "POST",
            "https://www.googleapis.com/youtube/v3/playlistItems?part=snippet",
            Some(serde_json::json!({
                "snippet": {
                    "playlistId": playlist_id,
                    "resourceId": { "kind": "youtube#video", "videoId": video_id }
                }
            })),
        )?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn cloud_playlist_remove_item(item_id: String) -> Result<(), String> {
    if item_id.trim().is_empty() || item_id.len() > 200 {
        return Err("无效的歌单项".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let mut url = Url::parse("https://www.googleapis.com/youtube/v3/playlistItems").unwrap();
        url.query_pairs_mut().append_pair("id", item_id.trim());
        let _ = youtube_api_call("DELETE", url.as_str(), None)?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn cloud_playlist_move_item(
    playlist_id: String,
    item_id: String,
    video_id: String,
    position: u32,
) -> Result<(), String> {
    if !crate::browser_sync::valid(&playlist_id)
        || item_id.trim().is_empty()
        || !crate::catalog::valid_id(&video_id)
    {
        return Err("无效的歌单项".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let _ = youtube_api_call(
            "PUT",
            "https://www.googleapis.com/youtube/v3/playlistItems?part=snippet",
            Some(serde_json::json!({
                "id": item_id.trim(),
                "snippet": {
                    "playlistId": playlist_id,
                    "resourceId": { "kind": "youtube#video", "videoId": video_id },
                    "position": position
                }
            })),
        )?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn authenticates_callback_state() {
        assert!(callback("/oauth2/callback?state=wrong&code=a", "right").is_none());
        assert!(callback("/other?state=right&code=a", "right").is_none());
        assert_eq!(
            callback("/oauth2/callback?state=right&code=a", "right"),
            Some(Ok("a".into()))
        );
        assert!(
            callback("/oauth2/callback?state=right&error=access_denied", "right")
                .unwrap()
                .is_err()
        );
    }
    #[test]
    fn rfc7636_challenge() {
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }
    #[test]
    fn rejects_generic_menu_labels_keeps_real_names() {
        assert_eq!(clean_profile_name("打开头像菜单"), "");
        assert_eq!(clean_profile_name("開啟頭像選單"), "");
        assert_eq!(clean_profile_name("Account Menu"), "");
        assert_eq!(clean_profile_name("  limyu  "), "limyu");
    }
}
