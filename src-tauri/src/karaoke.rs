use libloading::Library;
use rodio::Source;
use rustfft::{FftPlanner, num_complex::Complex};
use serde::{Deserialize, Serialize};
use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    fs,
    io::{BufReader, Read, Write},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};

static STATUS_TEXT: Mutex<Option<String>> = Mutex::new(None);
static ORT_ENV: OnceLock<Result<OrtRuntime, String>> = OnceLock::new();

#[repr(C)]
struct OrtApiBase {
    get_api: unsafe extern "system" fn(version: u32) -> *const *const c_void,
    get_version_string: unsafe extern "system" fn() -> *const c_char,
}

#[derive(Clone)]
struct OrtRuntime {
    table: *const *const c_void,
    env: *mut c_void,
    dml_append: Option<unsafe extern "system" fn(*mut c_void, c_int) -> *mut c_void>,
}

// OrtEnv and OrtApi function pointers are thread-safe per ONNX Runtime C API contract.
unsafe impl Send for OrtRuntime {}
unsafe impl Sync for OrtRuntime {}

impl OrtRuntime {
    unsafe fn fn_ptr<T>(&self, index: usize) -> T {
        unsafe {
            let p = *self.table.add(index);
            std::mem::transmute_copy(&p)
        }
    }

    unsafe fn check_status(&self, status: *mut c_void, ctx: &str) -> Result<(), String> {
        if status.is_null() {
            return Ok(());
        }
        unsafe {
            let get_err_msg: unsafe extern "system" fn(*const c_void) -> *const c_char = self.fn_ptr(2);
            let release_status: unsafe extern "system" fn(*mut c_void) = self.fn_ptr(93);
            let msg = CStr::from_ptr(get_err_msg(status))
                .to_string_lossy()
                .into_owned();
            release_status(status);
            Err(format!("{ctx}: {msg}"))
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct KaraokeConfig {
    pub model_tier: String,
    pub cache_limit_mb: u64,
    pub processor: String,
    pub vocal_mix: f32,
}

impl Default for KaraokeConfig {
    fn default() -> Self {
        Self {
            model_tier: "inst_hq5".into(),
            cache_limit_mb: 2048,
            processor: "auto".into(),
            vocal_mix: 0.0,
        }
    }
}

#[derive(Clone, Debug)]
struct DxgiGpuInfo {
    index: i32,
    name: String,
    vendor_id: u32,
    dedicated_vram_mb: u64,
}

#[repr(C)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[repr(C)]
struct DxgiAdapterDesc1 {
    description: [u16; 128],
    vendor_id: u32,
    device_id: u32,
    sub_sys_id: u32,
    revision: u32,
    dedicated_video_memory: usize,
    dedicated_system_memory: usize,
    shared_system_memory: usize,
    adapter_luid_low: u32,
    adapter_luid_high: i32,
    flags: u32,
}

fn gpu_priority_tier(g: &DxgiGpuInfo) -> u8 {
    match g.vendor_id {
        0x10DE => 3, // NVIDIA discrete GPU
        0x1002 if g.dedicated_vram_mb >= 1024 => 3, // AMD discrete Radeon GPU
        0x8086 if g.dedicated_vram_mb >= 2048 => 2, // Intel discrete Arc GPU
        0x1002 => 1, // AMD APU
        _ => 0,      // Intel iGPU / other hardware GPU
    }
}

fn enumerate_dxgi_gpus() -> &'static [DxgiGpuInfo] {
    static GPUS: OnceLock<Vec<DxgiGpuInfo>> = OnceLock::new();
    GPUS.get_or_init(|| {
        let mut list = Vec::new();
        unsafe {
            let Ok(lib) = Library::new("dxgi.dll") else {
                return list;
            };
            let Ok(create_factory) = lib.get::<unsafe extern "system" fn(
                *const Guid,
                *mut *mut c_void,
            ) -> i32>(b"CreateDXGIFactory1\0") else {
                return list;
            };
            // IID_IDXGIFactory1 = {770aae78-f26f-4dba-a829-253c83d1b387}
            let iid = Guid {
                data1: 0x770aae78,
                data2: 0xf26f,
                data3: 0x4dba,
                data4: [0xa8, 0x29, 0x25, 0x3c, 0x83, 0xd1, 0xb3, 0x87],
            };
            let mut factory: *mut c_void = std::ptr::null_mut();
            if create_factory(&iid, &mut factory) < 0 || factory.is_null() {
                return list;
            }
            let factory_vtbl = *(factory as *const *const *const c_void);
            let release_fn: unsafe extern "system" fn(*mut c_void) -> u32 =
                std::mem::transmute_copy(&*factory_vtbl.add(2));
            let enum_adapters1: unsafe extern "system" fn(
                *mut c_void,
                u32,
                *mut *mut c_void,
            ) -> i32 = std::mem::transmute_copy(&*factory_vtbl.add(12));

            for idx in 0u32..32 {
                let mut adapter: *mut c_void = std::ptr::null_mut();
                let hr = enum_adapters1(factory, idx, &mut adapter);
                if hr < 0 || adapter.is_null() {
                    break;
                }
                let ad_vtbl = *(adapter as *const *const *const c_void);
                let ad_release: unsafe extern "system" fn(*mut c_void) -> u32 =
                    std::mem::transmute_copy(&*ad_vtbl.add(2));
                let get_desc1: unsafe extern "system" fn(
                    *mut c_void,
                    *mut DxgiAdapterDesc1,
                ) -> i32 = std::mem::transmute_copy(&*ad_vtbl.add(10));

                let mut desc: DxgiAdapterDesc1 = std::mem::zeroed();
                if get_desc1(adapter, &mut desc) >= 0 {
                    let is_software = (desc.flags & 2) != 0 || desc.vendor_id == 0x1414;
                    if !is_software {
                        let end = desc
                            .description
                            .iter()
                            .position(|&c| c == 0)
                            .unwrap_or(desc.description.len());
                        let name = String::from_utf16_lossy(&desc.description[..end])
                            .trim()
                            .to_owned();
                        if !name.is_empty() {
                            list.push(DxgiGpuInfo {
                                index: idx as i32,
                                name,
                                vendor_id: desc.vendor_id,
                                dedicated_vram_mb: (desc.dedicated_video_memory as u64)
                                    / (1024 * 1024),
                            });
                        }
                    }
                }
                ad_release(adapter);
            }
            release_fn(factory);
        }
        list.sort_by(|a, b| {
            gpu_priority_tier(b)
                .cmp(&gpu_priority_tier(a))
                .then_with(|| b.dedicated_vram_mb.cmp(&a.dedicated_vram_mb))
                .then_with(|| a.index.cmp(&b.index))
        });
        list
    })
}

fn preferred_gpu_label() -> String {
    if let Some(gpu) = enumerate_dxgi_gpus().first() {
        if gpu.dedicated_vram_mb >= 1024 {
            format!(
                "{} ({:.1} GB · #{})",
                gpu.name,
                gpu.dedicated_vram_mb as f64 / 1024.0,
                gpu.index
            )
        } else {
            format!("{} (#{})", gpu.name, gpu.index)
        }
    } else {
        "CPU".into()
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeStatus {
    pub model_tier: String,
    pub model_installed: bool,
    pub model_bytes: u64,
    pub cache_limit_mb: u64,
    pub cache_bytes: u64,
    pub processor: String,
    pub preferred_gpu: String,
    pub status_text: String,
    pub vocal_mix: f32,
}

fn data_root(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_local_data_dir()
        .map_err(|_| "无法定位本地应用数据目录".to_string())
}

fn models_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = data_root(app)?.join("karaoke-models");
    fs::create_dir_all(&dir).map_err(|_| "无法创建 Karaoke 模型目录".to_string())?;
    Ok(dir)
}

fn cache_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = data_root(app)?.join("karaoke-cache");
    fs::create_dir_all(&dir).map_err(|_| "无法创建 Karaoke 缓存目录".to_string())?;
    Ok(dir)
}

fn model_filename(tier: &str) -> &'static str {
    match tier {
        "inst_hq5" => "mdx-inst-hq5.onnx",
        "voc_ft" => "mdx-voc-ft.onnx",
        "standard" => "mdx-inst-hq3.onnx",
        "kim_vocal" => "kim-vocal-2.onnx",
        "karaoke" => "uvr-mdxnet-kara-2.onnx",
        _ => "mdx-inst-light.onnx",
    }
}

fn model_url(tier: &str) -> &'static str {
    match tier {
        "inst_hq5" => "https://huggingface.co/Politrees/UVR_resources/resolve/main/models/MDXNet/UVR-MDX-NET-Inst_HQ_5.onnx",
        "voc_ft" => "https://huggingface.co/Politrees/UVR_resources/resolve/main/models/MDXNet/UVR-MDX-NET-Voc_FT.onnx",
        "standard" => "https://huggingface.co/Politrees/UVR_resources/resolve/main/models/MDXNet/UVR-MDX-NET-Inst_HQ_3.onnx",
        "kim_vocal" => "https://huggingface.co/Politrees/UVR_resources/resolve/main/models/MDXNet/Kim_Vocal_2.onnx",
        "karaoke" => "https://huggingface.co/Politrees/UVR_resources/resolve/main/models/MDXNet/UVR_MDXNET_KARA_2.onnx",
        _ => "https://huggingface.co/Politrees/UVR_resources/resolve/main/models/MDXNet/UVR-MDX-NET-Inst_1.onnx",
    }
}

fn load_config(app: &AppHandle) -> KaraokeConfig {
    let Ok(root) = data_root(app) else {
        return KaraokeConfig::default();
    };
    let path = root.join("karaoke-config.json");
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<KaraokeConfig>(&s).ok())
        .unwrap_or_default()
}

fn save_config(app: &AppHandle, cfg: &KaraokeConfig) -> Result<(), String> {
    let root = data_root(app)?;
    fs::create_dir_all(&root).map_err(|_| "无法创建数据目录".to_string())?;
    let bytes = serde_json::to_vec(cfg).map_err(|e| e.to_string())?;
    crate::resume::write(&root.join("karaoke-config.json"), &bytes)
}

fn set_session_status(text: impl Into<String>) {
    if let Ok(mut guard) = STATUS_TEXT.lock() {
        *guard = Some(text.into());
    }
}

fn get_session_status() -> String {
    STATUS_TEXT
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .unwrap_or_else(|| "本次会话尚未启用".into())
}

fn cache_size_bytes(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum()
}

fn enforce_cache_limit(dir: &Path, limit_mb: u64) {
    if limit_mb == 0 {
        return;
    }
    let limit_bytes = limit_mb.saturating_mul(1024 * 1024);
    let mut files: Vec<(PathBuf, u64, std::time::SystemTime)> = fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            let mtime = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            Some((e.path(), meta.len(), mtime))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total <= limit_bytes {
        return;
    }
    files.sort_by_key(|f| f.2);
    for (path, size, _) in files {
        if total <= limit_bytes {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(size);
        }
    }
}

fn build_status(app: &AppHandle) -> KaraokeStatus {
    let cfg = load_config(app);
    let model_path = models_dir(app)
        .ok()
        .map(|d| d.join(model_filename(&cfg.model_tier)));
    let model_bytes = model_path
        .as_ref()
        .and_then(|p| fs::metadata(p).ok())
        .map(|m| m.len())
        .unwrap_or(0);
    let cache_bytes = cache_dir(app).ok().map(|d| cache_size_bytes(&d)).unwrap_or(0);
    KaraokeStatus {
        model_tier: cfg.model_tier,
        model_installed: model_bytes > 1_000_000,
        model_bytes,
        cache_limit_mb: cfg.cache_limit_mb,
        cache_bytes,
        processor: cfg.processor,
        preferred_gpu: preferred_gpu_label(),
        status_text: get_session_status(),
        vocal_mix: cfg.vocal_mix.clamp(0.0, 1.0),
    }
}

#[tauri::command]
pub fn karaoke_status(app: AppHandle) -> KaraokeStatus {
    build_status(&app)
}

#[tauri::command]
pub fn karaoke_save_config(
    app: AppHandle,
    model_tier: String,
    cache_limit_mb: u64,
    processor: String,
    vocal_mix: Option<f32>,
) -> Result<KaraokeStatus, String> {
    let prev = load_config(&app);
    let cfg = KaraokeConfig {
        model_tier: match model_tier.as_str() {
            "inst_hq5" | "voc_ft" | "standard" | "kim_vocal" | "karaoke" => model_tier,
            _ => "light".into(),
        },
        cache_limit_mb: cache_limit_mb.min(20_480),
        processor: match processor.as_str() {
            "gpu" | "cpu" => processor,
            _ => "auto".into(),
        },
        vocal_mix: vocal_mix.unwrap_or(prev.vocal_mix).clamp(0.0, 1.0),
    };
    save_config(&app, &cfg)?;
    if let Ok(cdir) = cache_dir(&app) {
        enforce_cache_limit(&cdir, cfg.cache_limit_mb);
    }
    Ok(build_status(&app))
}

#[tauri::command]
pub async fn karaoke_download_model(app: AppHandle) -> Result<KaraokeStatus, String> {
    let cfg = load_config(&app);
    let tier = cfg.model_tier.clone();
    let mdir = models_dir(&app)?;
    let target = mdir.join(model_filename(&tier));
    let tmp = mdir.join(format!("{}.tmp", model_filename(&tier)));
    let url = model_url(&tier);
    set_session_status("正在下载 AI 人声分离模型…");

    tauri::async_runtime::spawn_blocking(move || {
        let mut builder =
            ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(300)));
        if let Some(proxy_url) = crate::settings_tools::current_proxy() {
            if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
                builder = builder.proxy(Some(proxy));
            }
        }
        let agent: ureq::Agent = builder.build().into();
        let mut resp = agent
            .get(url)
            .header("User-Agent", "YTM-Desk-Next/1.0.0")
            .call()
            .map_err(|_| "无法连接模型下载服务器，请检查网络或代理设置".to_string())?;
        if !resp.status().is_success() {
            return Err(format!("模型下载失败（HTTP {}）", resp.status().as_u16()));
        }
        let mut reader = resp.body_mut().as_reader();
        let mut file = fs::File::create(&tmp).map_err(|_| "无法写入模型文件".to_string())?;
        let mut buf = [0u8; 65536];
        let mut total = 0u64;
        loop {
            let n = reader
                .read(&mut buf)
                .map_err(|_| "模型下载流中断".to_string())?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n])
                .map_err(|_| "写入模型文件失败".to_string())?;
            total += n as u64;
        }
        file.flush().map_err(|_| "写入模型文件失败".to_string())?;
        if total < 1_000_000 {
            let _ = fs::remove_file(&tmp);
            return Err("下载的模型文件大小异常".into());
        }
        let _ = fs::remove_file(&target);
        fs::rename(&tmp, &target).map_err(|_| "保存模型文件失败".to_string())?;
        Ok(())
    })
    .await
    .map_err(|_| "模型下载任务已停止".to_string())??;

    set_session_status("模型已就绪，可离线生成伴奏");
    Ok(build_status(&app))
}

#[tauri::command]
pub fn karaoke_clear_cache(app: AppHandle) -> Result<KaraokeStatus, String> {
    let dir = cache_dir(&app)?;
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            if entry.path().is_file() {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    set_session_status("已清空伴奏缓存");
    Ok(build_status(&app))
}

fn download_file_to(url: &str, dest: &Path) -> Result<(), String> {
    let mut builder = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(180)));
    if let Some(proxy_url) = crate::settings_tools::current_proxy() {
        if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
            builder = builder.proxy(Some(proxy));
        }
    }
    let agent: ureq::Agent = builder.build().into();
    let mut resp = agent
        .get(url)
        .header("User-Agent", "YTM-Desk-Next/1.0.0")
        .call()
        .map_err(|_| "无法下载 ONNX Runtime 运行库，请检查网络或代理".to_string())?;
    if !resp.status().is_success() {
        return Err(format!("ONNX Runtime 下载失败（HTTP {}）", resp.status().as_u16()));
    }
    let mut reader = resp.body_mut().as_reader();
    let mut file = fs::File::create(dest).map_err(|_| "无法写入运行库文件".to_string())?;
    let mut buf = [0u8; 65536];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|_| "运行库下载流中断".to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|_| "写入运行库失败".to_string())?;
    }
    file.flush().map_err(|_| "写入运行库失败".to_string())?;
    Ok(())
}

fn ensure_onnxruntime_env(app: &AppHandle) -> Result<OrtRuntime, String> {
    ORT_ENV
        .get_or_init(|| {
            let mdir = models_dir(app)?;
            let dll = mdir.join("onnxruntime.dll");
            let exe_dll = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("onnxruntime.dll")));
            let chosen = if dll.is_file() {
                dll
            } else if let Some(ed) = exe_dll.filter(|p| p.is_file()) {
                ed
            } else {
                set_session_status("首次使用正在准备 ONNX Runtime DirectML 运行库…");
                let pkg = mdir.join("ort-dml.zip");
                let unpack = mdir.join("ort-unpack");
                let _ = fs::remove_dir_all(&unpack);
                download_file_to(
                    "https://www.nuget.org/api/v2/package/Microsoft.ML.OnnxRuntime.DirectML/1.20.1",
                    &pkg,
                )?;
                let mut ps_cmd = std::process::Command::new("powershell.exe");
                let status = crate::hide_console_window(&mut ps_cmd)
                    .args([
                        "-NoProfile",
                        "-Command",
                        &format!(
                            "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
                            pkg.display(),
                            unpack.display()
                        ),
                    ])
                    .status()
                    .map_err(|_| "无法解压 ONNX Runtime 运行库".to_string())?;
                let _ = fs::remove_file(&pkg);
                if !status.success() {
                    let _ = fs::remove_dir_all(&unpack);
                    return Err("解压 ONNX Runtime 失败".into());
                }
                let src_dll = unpack.join("runtimes/win-x64/native/onnxruntime.dll");
                if !src_dll.is_file() {
                    let _ = fs::remove_dir_all(&unpack);
                    return Err("运行库包内未找到 onnxruntime.dll".into());
                }
                fs::copy(&src_dll, &dll).map_err(|_| "保存 onnxruntime.dll 失败".to_string())?;
                let dml_src = unpack.join("runtimes/win-x64/native/DirectML.dll");
                if dml_src.is_file() {
                    let _ = fs::copy(&dml_src, mdir.join("DirectML.dll"));
                }
                let _ = fs::remove_dir_all(&unpack);
                dll
            };

            unsafe {
                let lib = Library::new(&chosen)
                    .map_err(|e| format!("加载 onnxruntime.dll 失败: {e}"))?;
                let get_api_base: unsafe extern "system" fn() -> *const OrtApiBase = *lib
                    .get(b"OrtGetApiBase\0")
                    .map_err(|e| format!("未找到 OrtGetApiBase: {e}"))?;
                let base = get_api_base();
                if base.is_null() {
                    return Err("OrtGetApiBase 返回空指针".into());
                }
                // Request API v14 (compatible across ONNX Runtime 1.14 .. 1.20+)
                let table = ((*base).get_api)(14);
                if table.is_null() {
                    return Err("onnxruntime.dll 不支持 ORT API v14".into());
                }
                let dml_append = lib
                    .get::<unsafe extern "system" fn(*mut c_void, c_int) -> *mut c_void>(
                        b"OrtSessionOptionsAppendExecutionProvider_DML\0",
                    )
                    .ok()
                    .map(|s| *s);
                // Keep library loaded for the lifetime of the process.
                std::mem::forget(lib);

                let mut rt = OrtRuntime {
                    table,
                    env: std::ptr::null_mut(),
                    dml_append,
                };
                let create_env: unsafe extern "system" fn(
                    c_int,
                    *const c_char,
                    *mut *mut c_void,
                ) -> *mut c_void = rt.fn_ptr(3);
                let log_id = CString::new("ytm-karaoke").unwrap();
                let mut env: *mut c_void = std::ptr::null_mut();
                rt.check_status(create_env(3, log_id.as_ptr(), &mut env), "创建 ONNX 环境失败")?;
                rt.env = env;
                Ok(rt)
            }
        })
        .clone()
}

fn transcode_to_wav_fallback(app: &AppHandle, input: &Path, out_wav: &Path) -> Result<(), String> {
    // 1. Try ffmpeg if available on PATH / next to executable
    let mut ff_cmd = std::process::Command::new("ffmpeg");
    let ff_status = crate::hide_console_window(&mut ff_cmd)
        .args(["-v", "error", "-y", "-i"])
        .arg(input)
        .args(["-vn", "-ac", "2", "-ar", "44100", "-f", "wav"])
        .arg(out_wav)
        .status();
    if ff_status.is_ok_and(|s| s.success()) && out_wav.is_file() {
        return Ok(());
    }

    // 2. Fallback to bundled tools/libmpv-2.dll (supports WebM/Opus, M4A/AAC, etc.)
    let mpv_dll = crate::catalog::preferred_mpv(app)
        .and_then(|p| p.parent().map(|d| d.join("libmpv-2.dll")))
        .filter(|p| p.is_file())
        .or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("tools").join("libmpv-2.dll")))
                .filter(|p| p.is_file())
        })
        .ok_or_else(|| "未找到音频解码器 (ffmpeg 或 libmpv-2.dll)".to_string())?;

    #[repr(C)]
    struct MpvEvent {
        event_id: c_int,
        error: c_int,
        reply_userdata: u64,
        data: *mut c_void,
    }

    unsafe {
        let lib = Library::new(&mpv_dll).map_err(|e| format!("加载 libmpv-2.dll 失败: {e}"))?;
        let mpv_create: unsafe extern "C" fn() -> *mut c_void =
            *lib.get(b"mpv_create\0").map_err(|e| format!("mpv_create: {e}"))?;
        let mpv_set_opt: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int =
            *lib.get(b"mpv_set_option_string\0").map_err(|e| format!("mpv_set_option_string: {e}"))?;
        let mpv_init: unsafe extern "C" fn(*mut c_void) -> c_int =
            *lib.get(b"mpv_initialize\0").map_err(|e| format!("mpv_initialize: {e}"))?;
        let mpv_cmd: unsafe extern "C" fn(*mut c_void, *const *const c_char) -> c_int =
            *lib.get(b"mpv_command\0").map_err(|e| format!("mpv_command: {e}"))?;
        let mpv_wait: unsafe extern "C" fn(*mut c_void, f64) -> *const MpvEvent =
            *lib.get(b"mpv_wait_event\0").map_err(|e| format!("mpv_wait_event: {e}"))?;
        let mpv_destroy: unsafe extern "C" fn(*mut c_void) =
            *lib.get(b"mpv_terminate_destroy\0").map_err(|e| format!("mpv_terminate_destroy: {e}"))?;

        let ctx = mpv_create();
        if ctx.is_null() {
            return Err("无法创建 libmpv 解码实例".into());
        }
        let set = |k: &str, v: &str| {
            let ck = CString::new(k).unwrap();
            let cv = CString::new(v).unwrap();
            mpv_set_opt(ctx, ck.as_ptr(), cv.as_ptr());
        };
        set("vid", "no");
        set("audio-display", "no");
        set("ao", "pcm");
        set("ao-pcm-waveheader", "yes");
        set("audio-channels", "stereo");
        set("audio-samplerate", "44100");
        let out_str = out_wav.to_string_lossy();
        set("ao-pcm-file", out_str.as_ref());

        if mpv_init(ctx) < 0 {
            mpv_destroy(ctx);
            return Err("初始化 libmpv 解码器失败".into());
        }
        let c_load = CString::new("loadfile").unwrap();
        let in_str = input.to_string_lossy();
        let c_in = CString::new(in_str.as_ref()).map_err(|_| "音频路径无效".to_string())?;
        let args = [c_load.as_ptr(), c_in.as_ptr(), std::ptr::null()];
        if mpv_cmd(ctx, args.as_ptr()) < 0 {
            mpv_destroy(ctx);
            return Err("libmpv 加载音频失败".into());
        }
        let wait_start = std::time::Instant::now();
        loop {
            let ev = mpv_wait(ctx, 10.0);
            if ev.is_null() {
                break;
            }
            let id = (*ev).event_id;
            if id == 7 || id == 1 {
                // MPV_EVENT_END_FILE (7) or MPV_EVENT_SHUTDOWN (1)
                break;
            }
            if wait_start.elapsed() > std::time::Duration::from_secs(90) {
                break;
            }
        }
        mpv_destroy(ctx);
    }

    if out_wav.is_file() {
        Ok(())
    } else {
        Err("libmpv 解码未生成 WAV 文件".into())
    }
}

fn decode_stereo_44100(app: &AppHandle, path: &Path) -> Result<(Vec<f32>, Vec<f32>), String> {
    let mut tmp_wav: Option<PathBuf> = None;
    let decoder = {
        let file = fs::File::open(path).map_err(|_| "无法打开歌曲音频文件".to_string())?;
        match rodio::Decoder::new(BufReader::new(file)) {
            Ok(d) => d,
            Err(_) => {
                let cdir = cache_dir(app)?;
                let wav = cdir.join(format!("_decode_{}.wav", std::process::id()));
                let _ = fs::remove_file(&wav);
                transcode_to_wav_fallback(app, path, &wav)?;
                let wf = fs::File::open(&wav).map_err(|_| "无法读取解码后的 WAV".to_string())?;
                tmp_wav = Some(wav);
                rodio::Decoder::new(BufReader::new(wf))
                    .map_err(|e| format!("音频解码失败: {e}"))?
            }
        }
    };
    let result = {
    let sr = decoder.sample_rate().max(8000);
    let ch = decoder.channels().max(1) as usize;
    let mut left = Vec::new();
    let mut right = Vec::new();
    let mut idx = 0usize;
    let mut cur_l = 0.0f32;
    for sample in decoder {
        let c = idx % ch;
        if c == 0 {
            cur_l = sample;
            if ch == 1 {
                left.push(cur_l);
                right.push(cur_l);
            }
        } else if c == 1 {
            left.push(cur_l);
            right.push(sample);
        }
        idx += 1;
    }
    if left.is_empty() {
        return Err("音频文件无有效采样数据".into());
    }
    if sr == 44100 {
        return Ok((left, right));
    }
    let ratio = 44100.0 / sr as f64;
    let new_len = ((left.len() as f64) * ratio).round() as usize;
    let mut out_l = Vec::with_capacity(new_len);
    let mut out_r = Vec::with_capacity(new_len);
    for i in 0..new_len {
        let src = (i as f64) / ratio;
        let i0 = (src.floor() as usize).min(left.len() - 1);
        let i1 = (i0 + 1).min(left.len() - 1);
        let frac = (src - i0 as f64) as f32;
        out_l.push(left[i0] * (1.0 - frac) + left[i1] * frac);
        out_r.push(right[i0] * (1.0 - frac) + right[i1] * frac);
    }
        (out_l, out_r)
    };
    if let Some(tw) = tmp_wav {
        let _ = fs::remove_file(tw);
    }
    Ok(result)
}

fn write_wav_stereo_44100(path: &Path, left: &[f32], right: &[f32]) -> Result<(), String> {
    let n = left.len().min(right.len());
    let data_bytes = (n * 4) as u32;
    let mut f = fs::File::create(path).map_err(|_| "无法创建伴奏 WAV 文件".to_string())?;
    f.write_all(b"RIFF").map_err(|e| e.to_string())?;
    f.write_all(&(36 + data_bytes).to_le_bytes())
        .map_err(|e| e.to_string())?;
    f.write_all(b"WAVEfmt ").map_err(|e| e.to_string())?;
    f.write_all(&16u32.to_le_bytes()).map_err(|e| e.to_string())?;
    f.write_all(&1u16.to_le_bytes()).map_err(|e| e.to_string())?;
    f.write_all(&2u16.to_le_bytes()).map_err(|e| e.to_string())?;
    f.write_all(&44100u32.to_le_bytes())
        .map_err(|e| e.to_string())?;
    f.write_all(&(44100u32 * 4).to_le_bytes())
        .map_err(|e| e.to_string())?;
    f.write_all(&4u16.to_le_bytes()).map_err(|e| e.to_string())?;
    f.write_all(&16u16.to_le_bytes()).map_err(|e| e.to_string())?;
    f.write_all(b"data").map_err(|e| e.to_string())?;
    f.write_all(&data_bytes.to_le_bytes())
        .map_err(|e| e.to_string())?;
    let mut buf = Vec::with_capacity(65536);
    for i in 0..n {
        let l = (left[i].clamp(-1.0, 1.0) * 32767.0) as i16;
        let r = (right[i].clamp(-1.0, 1.0) * 32767.0) as i16;
        buf.extend_from_slice(&l.to_le_bytes());
        buf.extend_from_slice(&r.to_le_bytes());
        if buf.len() >= 65536 {
            f.write_all(&buf).map_err(|e| e.to_string())?;
            buf.clear();
        }
    }
    if !buf.is_empty() {
        f.write_all(&buf).map_err(|e| e.to_string())?;
    }
    f.flush().map_err(|e| e.to_string())?;
    Ok(())
}

fn read_wav_stereo_44100(path: &Path) -> Result<(Vec<f32>, Vec<f32>), String> {
    let bytes = fs::read(path).map_err(|e| format!("读取 WAV 失败: {e}"))?;
    if bytes.len() <= 44 || &bytes[0..4] != b"RIFF" {
        return Err("无效的 WAV 文件".into());
    }
    // Locate 'data' chunk robustly
    let mut off = 12usize;
    let mut data_start = 44usize;
    let mut data_len = bytes.len().saturating_sub(44);
    while off + 8 <= bytes.len() {
        let cid = &bytes[off..off + 4];
        let clen = u32::from_le_bytes([bytes[off + 4], bytes[off + 5], bytes[off + 6], bytes[off + 7]]) as usize;
        if cid == b"data" {
            data_start = off + 8;
            data_len = clen.min(bytes.len().saturating_sub(data_start));
            break;
        }
        off = off.saturating_add(8).saturating_add(clen);
    }
    let samples = data_len / 4;
    let mut left = Vec::with_capacity(samples);
    let mut right = Vec::with_capacity(samples);
    let pcm = &bytes[data_start..data_start + samples * 4];
    for frame in pcm.chunks_exact(4) {
        let l = i16::from_le_bytes([frame[0], frame[1]]) as f32 / 32768.0;
        let r = i16::from_le_bytes([frame[2], frame[3]]) as f32 / 32768.0;
        left.push(l);
        right.push(r);
    }
    Ok((left, right))
}

fn render_vocal_guide_mix(
    app: &AppHandle,
    song_id: &str,
    inst_wav: &Path,
    vocal_mix: f32,
) -> Result<PathBuf, String> {
    let ratio = vocal_mix.clamp(0.0, 1.0);
    if ratio <= 0.01 {
        return Ok(inst_wav.to_path_buf());
    }
    let cdir = cache_dir(app)?;
    let orig_wav = cdir.join(format!("{song_id}_orig.wav"));
    let (orig_l, orig_r) = if orig_wav.is_file() {
        read_wav_stereo_44100(&orig_wav)?
    } else {
        let src = crate::catalog::ensure_song_file_for_karaoke(app, song_id)?;
        let (l, r) = decode_stereo_44100(app, &src)?;
        let _ = write_wav_stereo_44100(&orig_wav, &l, &r);
        (l, r)
    };
    let (inst_l, inst_r) = read_wav_stereo_44100(inst_wav)?;
    let n = inst_l.len().min(orig_l.len()).min(inst_r.len()).min(orig_r.len());
    let mut mix_l = Vec::with_capacity(n);
    let mut mix_r = Vec::with_capacity(n);
    let inv = 1.0 - ratio;
    for i in 0..n {
        // orig = inst + vocal => inst + ratio * vocal = inst * (1 - ratio) + orig * ratio
        mix_l.push((inst_l[i] * inv + orig_l[i] * ratio).clamp(-1.0, 1.0));
        mix_r.push((inst_r[i] * inv + orig_r[i] * ratio).clamp(-1.0, 1.0));
    }
    let pct = (ratio * 100.0).round() as u32;
    let out_path = cdir.join(format!("{song_id}_mix_{pct}.wav"));
    let tmp = out_path.with_extension("wav.tmp");
    write_wav_stereo_44100(&tmp, &mix_l, &mix_r)?;
    let _ = fs::remove_file(&out_path);
    fs::rename(&tmp, &out_path).map_err(|_| "保存导唱混音 WAV 失败".to_string())?;
    Ok(out_path)
}

fn separate_with_onnx(
    app: &AppHandle,
    rt: &OrtRuntime,
    model_path: &Path,
    input_audio: &Path,
    output_wav: &Path,
    is_vocal_model: bool,
    processor: &str,
) -> Result<String, String> {
    let started = Instant::now();

    struct SessionGuard<'a> {
        rt: &'a OrtRuntime,
        session: *mut c_void,
        opts: *mut c_void,
        mem_info: *mut c_void,
        allocator: *mut c_void,
        in_name: *mut c_char,
        out_name: *mut c_char,
    }
    impl Drop for SessionGuard<'_> {
        fn drop(&mut self) {
            unsafe {
                let allocator_free: unsafe extern "system" fn(*mut c_void, *mut c_void) =
                    self.rt.fn_ptr(76);
                let release_mem: unsafe extern "system" fn(*mut c_void) = self.rt.fn_ptr(94);
                let release_sess: unsafe extern "system" fn(*mut c_void) = self.rt.fn_ptr(95);
                let release_opts: unsafe extern "system" fn(*mut c_void) = self.rt.fn_ptr(100);
                if !self.allocator.is_null() {
                    if !self.in_name.is_null() {
                        allocator_free(self.allocator, self.in_name as *mut c_void);
                    }
                    if !self.out_name.is_null() {
                        allocator_free(self.allocator, self.out_name as *mut c_void);
                    }
                }
                if !self.mem_info.is_null() {
                    release_mem(self.mem_info);
                }
                if !self.session.is_null() {
                    release_sess(self.session);
                }
                if !self.opts.is_null() {
                    release_opts(self.opts);
                }
            }
        }
    }

    let mut guard = SessionGuard {
        rt,
        session: std::ptr::null_mut(),
        opts: std::ptr::null_mut(),
        mem_info: std::ptr::null_mut(),
        allocator: std::ptr::null_mut(),
        in_name: std::ptr::null_mut(),
        out_name: std::ptr::null_mut(),
    };

    let (used_gpu_name, dim_f, dim_t) = unsafe {
        let create_opts: unsafe extern "system" fn(*mut *mut c_void) -> *mut c_void = rt.fn_ptr(10);
        rt.check_status(create_opts(&mut guard.opts), "创建会话选项失败")?;

        let mut selected_gpu: Option<String> = None;
        if processor != "cpu" {
            if let Some(append_dml) = rt.dml_append {
                let release_status: unsafe extern "system" fn(*mut c_void) = rt.fn_ptr(93);
                let gpus = enumerate_dxgi_gpus();
                if !gpus.is_empty() {
                    for gpu in gpus {
                        let st = append_dml(guard.opts, gpu.index);
                        if st.is_null() {
                            selected_gpu = Some(gpu.name.clone());
                            break;
                        } else {
                            release_status(st);
                        }
                    }
                } else {
                    let st = append_dml(guard.opts, 0);
                    if st.is_null() {
                        selected_gpu = Some("DirectML GPU #0".into());
                    } else {
                        release_status(st);
                    }
                }
            }
        }

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::ffi::OsStrExt;
            let create_session: unsafe extern "system" fn(
                *const c_void,
                *const u16,
                *const c_void,
                *mut *mut c_void,
            ) -> *mut c_void = rt.fn_ptr(7);
            let wide_path: Vec<u16> = model_path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            rt.check_status(
                create_session(rt.env, wide_path.as_ptr(), guard.opts, &mut guard.session),
                "加载 ONNX 模型失败",
            )?;
        }
        #[cfg(not(target_os = "windows"))]
        {
            let create_session: unsafe extern "system" fn(
                *const c_void,
                *const c_char,
                *const c_void,
                *mut *mut c_void,
            ) -> *mut c_void = rt.fn_ptr(7);
            let c_path = CString::new(model_path.to_string_lossy().as_bytes())
                .map_err(|_| "ONNX 模型路径无效".to_string())?;
            rt.check_status(
                create_session(rt.env, c_path.as_ptr(), guard.opts, &mut guard.session),
                "加载 ONNX 模型失败",
            )?;
        }

        let get_alloc: unsafe extern "system" fn(*mut *mut c_void) -> *mut c_void = rt.fn_ptr(78);
        rt.check_status(get_alloc(&mut guard.allocator), "获取分配器失败")?;

        let get_in_name: unsafe extern "system" fn(
            *const c_void,
            usize,
            *mut c_void,
            *mut *mut c_char,
        ) -> *mut c_void = rt.fn_ptr(36);
        let get_out_name: unsafe extern "system" fn(
            *const c_void,
            usize,
            *mut c_void,
            *mut *mut c_char,
        ) -> *mut c_void = rt.fn_ptr(37);
        rt.check_status(
            get_in_name(guard.session, 0, guard.allocator, &mut guard.in_name),
            "获取模型输入名失败",
        )?;
        rt.check_status(
            get_out_name(guard.session, 0, guard.allocator, &mut guard.out_name),
            "获取模型输出名失败",
        )?;

        let create_cpu_mem: unsafe extern "system" fn(c_int, c_int, *mut *mut c_void) -> *mut c_void =
            rt.fn_ptr(69);
        rt.check_status(create_cpu_mem(1, 0, &mut guard.mem_info), "创建 CPU 内存信息失败")?;

        let mut dims = (3072usize, 256usize);
        let get_in_type: unsafe extern "system" fn(
            *const c_void,
            usize,
            *mut *mut c_void,
        ) -> *mut c_void = rt.fn_ptr(33);
        let mut type_info: *mut c_void = std::ptr::null_mut();
        if get_in_type(guard.session, 0, &mut type_info).is_null() && !type_info.is_null() {
            let cast_tensor: unsafe extern "system" fn(
                *const c_void,
                *mut *const c_void,
            ) -> *mut c_void = rt.fn_ptr(55);
            let mut tensor_info: *const c_void = std::ptr::null();
            if cast_tensor(type_info, &mut tensor_info).is_null() && !tensor_info.is_null() {
                let get_dim_cnt: unsafe extern "system" fn(*const c_void, *mut usize) -> *mut c_void =
                    rt.fn_ptr(61);
                let mut cnt = 0usize;
                if get_dim_cnt(tensor_info, &mut cnt).is_null() && cnt >= 4 {
                    let get_dims: unsafe extern "system" fn(
                        *const c_void,
                        *mut i64,
                        usize,
                    ) -> *mut c_void = rt.fn_ptr(62);
                    let mut shape = vec![0i64; cnt];
                    if get_dims(tensor_info, shape.as_mut_ptr(), cnt).is_null() {
                        let f = if shape[2] > 0 { shape[2] as usize } else { 3072 };
                        let t = if shape[3] > 0 { shape[3] as usize } else { 256 };
                        dims = (f, t);
                    }
                }
            }
            let release_type: unsafe extern "system" fn(*mut c_void) = rt.fn_ptr(98);
            release_type(type_info);
        }
        (selected_gpu, dims.0, dims.1)
    };

    let n_fft = dim_f * 2;
    let hop = 1024usize;
    let chunk_frames = dim_t;
    let chunk_samples = (chunk_frames - 1) * hop + n_fft;

    let (src_l, src_r) = decode_stereo_44100(app, input_audio)?;
    let total_len = src_l.len();

    let pad = n_fft / 2;
    let mut padded_l = vec![0.0f32; total_len + pad * 2];
    let mut padded_r = vec![0.0f32; total_len + pad * 2];
    padded_l[pad..pad + total_len].copy_from_slice(&src_l);
    padded_r[pad..pad + total_len].copy_from_slice(&src_r);

    let hann: Vec<f32> = (0..n_fft)
        .map(|i| {
            let x = std::f32::consts::PI * 2.0 * (i as f32) / (n_fft as f32);
            0.5 * (1.0 - x.cos())
        })
        .collect();

    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(n_fft);
    let ifft = planner.plan_fft_inverse(n_fft);

    let mut out_l = vec![0.0f32; padded_l.len() + chunk_samples];
    let mut out_r = vec![0.0f32; padded_r.len() + chunk_samples];
    let mut norm = vec![0.0f32; padded_l.len() + chunk_samples];

    let step_samples = (chunk_frames / 2).max(1) * hop;
    let mut pos = 0usize;
    let mut fft_buf = vec![Complex::new(0.0f32, 0.0f32); n_fft];

    let stride_c = dim_f * chunk_frames;
    let mut input_vec = vec![0.0f32; 4 * stride_c];

    while pos < padded_l.len() {
        input_vec.fill(0.0);
        for t in 0..chunk_frames {
            let start = pos + t * hop;
            for ch in 0..2 {
                let src = if ch == 0 { &padded_l } else { &padded_r };
                for i in 0..n_fft {
                    let s = src.get(start + i).copied().unwrap_or(0.0);
                    fft_buf[i] = Complex::new(s * hann[i], 0.0);
                }
                fft.process(&mut fft_buf);
                let re_base = (ch * 2) * stride_c;
                let im_base = (ch * 2 + 1) * stride_c;
                for f in 0..dim_f {
                    let idx = f * chunk_frames + t;
                    input_vec[re_base + idx] = fft_buf[f].re;
                    input_vec[im_base + idx] = fft_buf[f].im;
                }
            }
        }

        let input_shape = [1i64, 4, dim_f as i64, chunk_frames as i64];
        let mut in_val: *mut c_void = std::ptr::null_mut();
        let mut out_val: *mut c_void = std::ptr::null_mut();
        let out_slice: &[f32] = unsafe {
            let create_tensor: unsafe extern "system" fn(
                *const c_void,
                *mut c_void,
                usize,
                *const i64,
                usize,
                c_int,
                *mut *mut c_void,
            ) -> *mut c_void = rt.fn_ptr(49);
            let run_fn: unsafe extern "system" fn(
                *mut c_void,
                *const c_void,
                *const *const c_char,
                *const *const c_void,
                usize,
                *const *const c_char,
                usize,
                *mut *mut c_void,
            ) -> *mut c_void = rt.fn_ptr(9);
            let get_data: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> *mut c_void =
                rt.fn_ptr(51);
            let release_val: unsafe extern "system" fn(*mut c_void) = rt.fn_ptr(96);

            let byte_len = input_vec.len() * std::mem::size_of::<f32>();
            // ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT == 1
            if let Err(e) = rt.check_status(
                create_tensor(
                    guard.mem_info,
                    input_vec.as_mut_ptr() as *mut c_void,
                    byte_len,
                    input_shape.as_ptr(),
                    input_shape.len(),
                    1,
                    &mut in_val,
                ),
                "构造模型输入张量失败",
            ) {
                return Err(e);
            }

            let in_names = [guard.in_name as *const c_char];
            let out_names = [guard.out_name as *const c_char];
            let in_vals = [in_val as *const c_void];
            let run_res = rt.check_status(
                run_fn(
                    guard.session,
                    std::ptr::null(),
                    in_names.as_ptr(),
                    in_vals.as_ptr(),
                    1,
                    out_names.as_ptr(),
                    1,
                    &mut out_val,
                ),
                "ONNX 推理失败",
            );
            release_val(in_val);
            if let Err(e) = run_res {
                if !out_val.is_null() {
                    release_val(out_val);
                }
                return Err(e);
            }

            let mut out_ptr: *mut c_void = std::ptr::null_mut();
            if let Err(e) = rt.check_status(get_data(out_val, &mut out_ptr), "读取 ONNX 输出失败") {
                release_val(out_val);
                return Err(e);
            }
            if out_ptr.is_null() {
                release_val(out_val);
                return Err("ONNX 输出张量指针为空".into());
            }
            std::slice::from_raw_parts(out_ptr as *const f32, 4 * stride_c)
        };

        let inv_scale = 1.0f32 / (n_fft as f32);
        for t in 0..chunk_frames {
            let start = pos + t * hop;
            for ch in 0..2 {
                let re_base = (ch * 2) * stride_c;
                let im_base = (ch * 2 + 1) * stride_c;
                fft_buf.fill(Complex::new(0.0, 0.0));
                for f in 0..dim_f {
                    let idx = f * chunk_frames + t;
                    let mut re = out_slice[re_base + idx];
                    let mut im = out_slice[im_base + idx];
                    if is_vocal_model {
                        re = input_vec[re_base + idx] - re;
                        im = input_vec[im_base + idx] - im;
                    }
                    fft_buf[f] = Complex::new(re, im);
                    if f > 0 && f < dim_f {
                        fft_buf[n_fft - f] = Complex::new(re, -im);
                    }
                }
                ifft.process(&mut fft_buf);
                let dst = if ch == 0 { &mut out_l } else { &mut out_r };
                for i in 0..n_fft {
                    let w = hann[i];
                    dst[start + i] += fft_buf[i].re * inv_scale * w;
                    if ch == 0 {
                        norm[start + i] += w * w;
                    }
                }
            }
        }
        unsafe {
            let release_val: unsafe extern "system" fn(*mut c_void) = rt.fn_ptr(96);
            release_val(out_val);
        }
        pos += step_samples;
    }

    for i in 0..padded_l.len() {
        let d = norm[i].max(1e-6);
        out_l[i] /= d;
        out_r[i] /= d;
    }

    let final_l = &out_l[pad..pad + total_len];
    let final_r = &out_r[pad..pad + total_len];
    let tmp_wav = output_wav.with_extension("wav.tmp");
    write_wav_stereo_44100(&tmp_wav, final_l, final_r)?;
    let _ = fs::remove_file(output_wav);
    fs::rename(&tmp_wav, output_wav).map_err(|_| "保存伴奏 WAV 失败".to_string())?;

    let elapsed = started.elapsed().as_secs_f32();
    let hw = match used_gpu_name {
        Some(name) => format!("DirectML GPU ({name})"),
        None => "CPU".into(),
    };
    Ok(format!("已通过 {hw} 完成 AI 人声分离 ({elapsed:.1}s)"))
}

pub(crate) fn ensure_karaoke_wav_for_lan(
    app: &AppHandle,
    song_id: &str,
    vocal_mix: f32,
) -> Result<PathBuf, String> {
    if !crate::catalog::valid_id(song_id) {
        return Err("无效的歌曲 ID".into());
    }
    let cfg = load_config(app);
    let mdir = models_dir(app)?;
    let model_path = mdir.join(model_filename(&cfg.model_tier));
    if !model_path.is_file() {
        return Err("PC 端尚未下载 AI 人声分离模型".into());
    }
    let cdir = cache_dir(app)?;
    let cached_wav = cdir.join(format!("{song_id}_{}.wav", cfg.model_tier));
    if !cached_wav.is_file() {
        set_session_status("正在为手机端运行 PC 独显 AI 人声分离…");
        let is_vocal = matches!(cfg.model_tier.as_str(), "kim_vocal" | "voc_ft");
        let env = ensure_onnxruntime_env(app)?;
        let src = crate::catalog::ensure_song_file_for_karaoke(app, song_id)?;
        let msg = separate_with_onnx(app, &env, &model_path, &src, &cached_wav, is_vocal, &cfg.processor)?;
        enforce_cache_limit(&cdir, cfg.cache_limit_mb);
        set_session_status(msg);
    }
    render_vocal_guide_mix(app, song_id, &cached_wav, vocal_mix)
}

#[tauri::command]
pub async fn karaoke_prepare_and_play(
    app: AppHandle,
    song_id: String,
    enable: bool,
    position: Option<f64>,
    vocal_mix: Option<f32>,
) -> Result<KaraokeStatus, String> {
    if !crate::catalog::valid_id(&song_id) {
        return Err("无效的歌曲 ID".into());
    }
    let pos = position.unwrap_or(0.0).max(0.0);

    if !enable {
        let app_clone = app.clone();
        let sid = song_id.clone();
        let orig = tauri::async_runtime::spawn_blocking(move || {
            crate::catalog::ensure_song_file_for_karaoke(&app_clone, &sid)
        })
        .await
        .map_err(|_| "恢复原唱音轨失败".to_string())??;
        let playback = app.state::<crate::playback::Playback>().inner().clone();
        playback
            .request(crate::playback::Command::SwitchCurrentAudio(orig, pos))
            .await?;
        set_session_status("已切回原唱音轨");
        return Ok(build_status(&app));
    }

    let mut cfg = load_config(&app);
    if let Some(mix) = vocal_mix {
        cfg.vocal_mix = mix.clamp(0.0, 1.0);
        let _ = save_config(&app, &cfg);
    }
    let mdir = models_dir(&app)?;
    let model_path = mdir.join(model_filename(&cfg.model_tier));
    if !model_path.is_file() {
        return Err("请先在「设置 → 播放设置 → KARAOKE」下载 AI 模型".into());
    }
    let cdir = cache_dir(&app)?;
    let cached_wav = cdir.join(format!("{song_id}_{}.wav", cfg.model_tier));

    if !cached_wav.is_file() {
        set_session_status("正在进行 ONNX AI 人声分离…");
        let app_clone = app.clone();
        let sid = song_id.clone();
        let is_vocal = matches!(cfg.model_tier.as_str(), "kim_vocal" | "voc_ft");
        let proc_mode = cfg.processor.clone();
        let limit_mb = cfg.cache_limit_mb;
        let out_wav = cached_wav.clone();

        let status_msg = tauri::async_runtime::spawn_blocking(move || {
            let env = ensure_onnxruntime_env(&app_clone)?;
            let src = crate::catalog::ensure_song_file_for_karaoke(&app_clone, &sid)?;
            let msg = separate_with_onnx(&app_clone, &env, &model_path, &src, &out_wav, is_vocal, &proc_mode)?;
            enforce_cache_limit(&cdir, limit_mb);
            Ok::<String, String>(msg)
        })
        .await
        .map_err(|_| "AI 分离任务已中断".to_string())??;
        set_session_status(status_msg);
    } else {
        set_session_status("命中本地 AI 伴奏缓存 · 秒切换");
    }

    let mix_ratio = cfg.vocal_mix.clamp(0.0, 1.0);
    let target_wav = if mix_ratio > 0.01 {
        let app_clone = app.clone();
        let sid = song_id.clone();
        let inst = cached_wav.clone();
        tauri::async_runtime::spawn_blocking(move || render_vocal_guide_mix(&app_clone, &sid, &inst, mix_ratio))
            .await
            .map_err(|_| "导唱混音生成失败".to_string())??
    } else {
        cached_wav
    };

    let playback = app.state::<crate::playback::Playback>().inner().clone();
    playback
        .request(crate::playback::Command::SwitchCurrentAudio(target_wav, pos))
        .await?;
    Ok(build_status(&app))
}

fn apply_key_tempo(
    mut effects: crate::resume::AudioEffects,
    pitch: Option<i8>,
    speed: Option<f32>,
) -> Result<crate::resume::AudioEffects, String> {
    if let Some(p) = pitch {
        if !(-12..=12).contains(&p) {
            return Err("升降调需介于 -12 至 +12 半音之间".into());
        }
        effects.pitch = p;
    }
    if let Some(s) = speed {
        if !s.is_finite() || !(0.5..=2.0).contains(&s) {
            return Err("播放速度需介于 0.5x 至 2.0x 之间".into());
        }
        effects.speed = (s * 100.0).round() / 100.0;
    }
    effects.validated()
}

#[tauri::command]
pub async fn karaoke_set_key_tempo(
    pitch: Option<i8>,
    speed: Option<f32>,
    playback: tauri::State<'_, crate::playback::Playback>,
) -> Result<crate::playback::Snapshot, String> {
    let snap = playback.request(crate::playback::Command::Snapshot).await?;
    let next = apply_key_tempo(snap.audio_effects, pitch, speed)?;
    playback
        .request(crate::playback::Command::AudioEffects(next))
        .await
}

#[tauri::command]
pub async fn karaoke_set_vocal_mix(
    app: AppHandle,
    song_id: String,
    vocal_mix: f32,
    position: Option<f64>,
) -> Result<KaraokeStatus, String> {
    let ratio = vocal_mix.clamp(0.0, 1.0);
    let mut cfg = load_config(&app);
    cfg.vocal_mix = ratio;
    save_config(&app, &cfg)?;
    if crate::catalog::valid_id(&song_id) {
        let cdir = cache_dir(&app)?;
        let inst = cdir.join(format!("{song_id}_{}.wav", cfg.model_tier));
        if inst.is_file() {
            let pos = position.unwrap_or(0.0).max(0.0);
            let app_clone = app.clone();
            let sid = song_id.clone();
            let mixed = tauri::async_runtime::spawn_blocking(move || {
                render_vocal_guide_mix(&app_clone, &sid, &inst, ratio)
            })
            .await
            .map_err(|_| "调整导唱人声比例失败".to_string())??;
            let playback = app.state::<crate::playback::Playback>().inner().clone();
            playback
                .request(crate::playback::Command::SwitchCurrentAudio(mixed, pos))
                .await?;
            let pct = (ratio * 100.0).round() as u32;
            set_session_status(if pct == 0 {
                "纯伴奏模式 (0% 原唱)".into()
            } else {
                format!("导唱模式 · 原唱保留 {pct}%")
            });
        }
    }
    Ok(build_status(&app))
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PitchBar {
    pub start: f32,
    pub end: f32,
    pub midi: f32,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KaraokePitchMap {
    pub song_id: String,
    pub hop_sec: f32,
    pub min_midi: f32,
    pub max_midi: f32,
    pub frames: Vec<f32>,
    pub bars: Vec<PitchBar>,
}

fn extract_pitch_map_from_vocal(song_id: &str, vocal: &[f32]) -> KaraokePitchMap {
    const SR: f32 = 44100.0;
    const WIN: usize = 2048;
    const N_FFT: usize = 4096;
    const HOP: usize = 882; // exact 20ms (50 fps)
    const MIN_LAG: usize = 42; // ~1050 Hz
    const MAX_LAG: usize = 538; // ~82 Hz

    // Gentle 85 Hz 1-pole high-pass to strip residual sub-bass rumble
    let hp_alpha = 0.988f32;
    let mut hp_prev_x = 0.0f32;
    let mut hp_prev_y = 0.0f32;
    let mut cleaned = Vec::with_capacity(vocal.len());
    for &s in vocal {
        let y = hp_alpha * (hp_prev_y + s - hp_prev_x);
        hp_prev_x = s;
        hp_prev_y = y;
        cleaned.push(y);
    }

    let n_frames = if cleaned.len() >= WIN {
        (cleaned.len() - WIN) / HOP + 1
    } else {
        0
    };
    let mut planner = FftPlanner::<f32>::new();
    let fft_fwd = planner.plan_fft_forward(N_FFT);
    let fft_inv = planner.plan_fft_inverse(N_FFT);
    let mut buf = vec![Complex::new(0.0f32, 0.0f32); N_FFT];
    let mut sq_pref = vec![0.0f32; WIN + 1];
    let mut nsdf = vec![0.0f32; MAX_LAG + 2];
    let mut raw_frames = Vec::with_capacity(n_frames);

    for f in 0..n_frames {
        let off = f * HOP;
        let seg = &cleaned[off..off + WIN];
        let mut mean = 0.0f32;
        for &s in seg {
            mean += s;
        }
        mean /= WIN as f32;

        sq_pref[0] = 0.0;
        for i in 0..WIN {
            let v = seg[i] - mean;
            sq_pref[i + 1] = sq_pref[i] + v * v;
            buf[i] = Complex::new(v, 0.0);
        }
        let rms = (sq_pref[WIN] / WIN as f32).sqrt();
        if rms < 0.014 {
            raw_frames.push(0.0);
            continue;
        }
        for i in WIN..N_FFT {
            buf[i] = Complex::new(0.0, 0.0);
        }
        fft_fwd.process(&mut buf);
        for c in &mut buf {
            *c = Complex::new(c.norm_sqr(), 0.0);
        }
        fft_inv.process(&mut buf);

        let inv_n = 1.0 / N_FFT as f32;
        let total_sq = sq_pref[WIN];
        for tau in 0..=(MAX_LAG + 1) {
            let acf = buf[tau].re * inv_n;
            let m = sq_pref[WIN - tau] + (total_sq - sq_pref[tau]);
            nsdf[tau] = if m > 1e-8 { (2.0 * acf / m).clamp(-1.0, 1.0) } else { 0.0 };
        }

        // MPM key maxima after first zero-crossing
        let mut passed_zero = false;
        let mut best_in_lobe_tau = 0usize;
        let mut best_in_lobe_val = 0.0f32;
        let mut peaks: Vec<(usize, f32)> = Vec::with_capacity(16);
        for tau in 1..=MAX_LAG {
            let v = nsdf[tau];
            if !passed_zero {
                if v <= 0.0 {
                    passed_zero = true;
                }
                continue;
            }
            if v > 0.0 {
                if tau >= MIN_LAG && v > best_in_lobe_val {
                    best_in_lobe_val = v;
                    best_in_lobe_tau = tau;
                }
            } else if best_in_lobe_tau > 0 {
                peaks.push((best_in_lobe_tau, best_in_lobe_val));
                best_in_lobe_tau = 0;
                best_in_lobe_val = 0.0;
            }
        }
        if best_in_lobe_tau > 0 {
            peaks.push((best_in_lobe_tau, best_in_lobe_val));
        }

        let max_peak = peaks.iter().map(|p| p.1).fold(0.0f32, f32::max);
        if max_peak < 0.60 {
            raw_frames.push(0.0);
            continue;
        }
        let threshold = max_peak * 0.86;
        let Some(&(tau, _)) = peaks.iter().find(|p| p.1 >= threshold) else {
            raw_frames.push(0.0);
            continue;
        };
        // Parabolic interpolation around peak lag
        let y0 = nsdf[tau - 1];
        let y1 = nsdf[tau];
        let y2 = nsdf[tau + 1];
        let denom = y0 - 2.0 * y1 + y2;
        let delta = if denom.abs() > 1e-6 {
            (0.5 * (y0 - y2) / denom).clamp(-0.5, 0.5)
        } else {
            0.0
        };
        let exact_tau = (tau as f32) + delta;
        let freq = SR / exact_tau;
        let midi = 69.0 + 12.0 * (freq / 440.0).log2();
        if (38.0..=86.0).contains(&midi) {
            raw_frames.push((midi * 10.0).round() / 10.0);
        } else {
            raw_frames.push(0.0);
        }
    }

    // 5-frame median smoothing over voiced points to eliminate isolated octave spikes
    let mut frames = raw_frames.clone();
    for i in 0..raw_frames.len() {
        if raw_frames[i] <= 0.0 {
            continue;
        }
        let lo = i.saturating_sub(2);
        let hi = (i + 2).min(raw_frames.len() - 1);
        let mut win_vals = [0.0f32; 5];
        let mut cnt = 0usize;
        for j in lo..=hi {
            if raw_frames[j] > 0.0 {
                win_vals[cnt] = raw_frames[j];
                cnt += 1;
            }
        }
        if cnt >= 3 {
            win_vals[..cnt].sort_by(|a, b| a.total_cmp(b));
            frames[i] = win_vals[cnt / 2];
        } else if cnt == 1 {
            frames[i] = 0.0;
        }
    }

    // Group continuous voiced frames into clean karaoke guide bars
    let hop_sec = HOP as f32 / SR;
    let mut bars: Vec<PitchBar> = Vec::new();
    let mut cur_start: Option<usize> = None;
    let mut cur_last: usize = 0;
    let mut cur_sum = 0.0f32;
    let mut cur_cnt = 0usize;

    let flush_bar = |bars: &mut Vec<PitchBar>, start_opt: Option<usize>, last: usize, sum: f32, cnt: usize| {
        if let Some(s) = start_opt {
            let dur = (last - s + 1) as f32 * hop_sec;
            if dur >= 0.09 && cnt >= 3 {
                let avg_midi = ((sum / cnt as f32) * 2.0).round() / 2.0; // quantize to 0.5 semitone for crisp bars
                bars.push(PitchBar {
                    start: (s as f32 * hop_sec * 100.0).round() / 100.0,
                    end: (((last + 1) as f32 * hop_sec) * 100.0).round() / 100.0,
                    midi: avg_midi,
                });
            }
        }
    };

    for (i, &m) in frames.iter().enumerate() {
        if m <= 0.0 {
            if let Some(_) = cur_start {
                if i.saturating_sub(cur_last) > 2 {
                    flush_bar(&mut bars, cur_start, cur_last, cur_sum, cur_cnt);
                    cur_start = None;
                    cur_sum = 0.0;
                    cur_cnt = 0;
                }
            }
            continue;
        }
        if cur_start.is_none() {
            cur_start = Some(i);
            cur_last = i;
            cur_sum = m;
            cur_cnt = 1;
        } else {
            let avg = cur_sum / cur_cnt as f32;
            if (m - avg).abs() <= 0.90 && i.saturating_sub(cur_last) <= 2 {
                cur_last = i;
                cur_sum += m;
                cur_cnt += 1;
            } else {
                flush_bar(&mut bars, cur_start, cur_last, cur_sum, cur_cnt);
                cur_start = Some(i);
                cur_last = i;
                cur_sum = m;
                cur_cnt = 1;
            }
        }
    }
    flush_bar(&mut bars, cur_start, cur_last, cur_sum, cur_cnt);

    // Compute robust vocal range (5th..95th percentile) for ideal canvas framing
    let mut voiced: Vec<f32> = bars.iter().map(|b| b.midi).collect();
    voiced.sort_by(|a, b| a.total_cmp(b));
    let (min_midi, max_midi) = if voiced.len() >= 4 {
        let p05 = voiced[voiced.len() / 20];
        let p95 = voiced[(voiced.len() * 19) / 20];
        ((p05 - 3.0).floor().max(36.0), (p95 + 3.0).ceil().min(88.0))
    } else {
        (48.0, 74.0)
    };

    KaraokePitchMap {
        song_id: song_id.to_string(),
        hop_sec,
        min_midi,
        max_midi,
        frames,
        bars,
    }
}

#[tauri::command]
pub async fn karaoke_pitch_map(
    app: AppHandle,
    song_id: String,
) -> Result<KaraokePitchMap, String> {
    if !crate::catalog::valid_id(&song_id) {
        return Err("无效的歌曲 ID".into());
    }
    let cfg = load_config(&app);
    let cdir = cache_dir(&app)?;
    let pitch_path = cdir.join(format!("{song_id}_{}.pitch.json", cfg.model_tier));
    if pitch_path.is_file() {
        if let Ok(raw) = fs::read_to_string(&pitch_path) {
            if let Ok(parsed) = serde_json::from_str::<KaraokePitchMap>(&raw) {
                if !parsed.bars.is_empty() {
                    return Ok(parsed);
                }
            }
        }
    }

    let app_clone = app.clone();
    let sid = song_id.clone();
    let tier = cfg.model_tier.clone();
    tauri::async_runtime::spawn_blocking(move || {
        // Ensure AI instrumental stem exists (runs GPU ONNX separation if needed)
        let inst_wav = ensure_karaoke_wav_for_lan(&app_clone, &sid, 0.0)?;
        let cdir = cache_dir(&app_clone)?;
        let orig_wav = cdir.join(format!("{sid}_orig.wav"));
        let (orig_l, orig_r) = if orig_wav.is_file() {
            read_wav_stereo_44100(&orig_wav)?
        } else {
            let src = crate::catalog::ensure_song_file_for_karaoke(&app_clone, &sid)?;
            let (l, r) = decode_stereo_44100(&app_clone, &src)?;
            let _ = write_wav_stereo_44100(&orig_wav, &l, &r);
            (l, r)
        };
        let (inst_l, inst_r) = read_wav_stereo_44100(&inst_wav)?;
        let n = orig_l.len().min(inst_l.len()).min(orig_r.len()).min(inst_r.len());
        let mut dry_vocal = Vec::with_capacity(n);
        for i in 0..n {
            let vl = orig_l[i] - inst_l[i];
            let vr = orig_r[i] - inst_r[i];
            dry_vocal.push((vl + vr) * 0.5);
        }
        let map = extract_pitch_map_from_vocal(&sid, &dry_vocal);
        let save_path = cdir.join(format!("{sid}_{tier}.pitch.json"));
        if let Ok(json) = serde_json::to_string(&map) {
            let _ = fs::write(save_path, json);
        }
        Ok::<KaraokePitchMap, String>(map)
    })
    .await
    .map_err(|_| "音高图提取任务中断".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_key_and_tempo_updates_preserving_other_effects() {
        let mut base = crate::resume::AudioEffects::default();
        base.loudness_normalization = true;
        base.crossfade_seconds = 4;

        let updated = apply_key_tempo(base, Some(-3), Some(0.9)).unwrap();
        assert_eq!(updated.pitch, -3);
        assert!((updated.speed - 0.9).abs() < 1e-6);
        assert!(updated.loudness_normalization);
        assert_eq!(updated.crossfade_seconds, 4);

        let pitch_only = apply_key_tempo(updated, Some(6), None).unwrap();
        assert_eq!(pitch_only.pitch, 6);
        assert!((pitch_only.speed - 0.9).abs() < 1e-6);

        assert!(apply_key_tempo(base, Some(13), None).is_err());
        assert!(apply_key_tempo(base, None, Some(2.5)).is_err());
        assert!(apply_key_tempo(base, None, Some(f32::NAN)).is_err());
    }
}
