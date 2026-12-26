use crate::{CmdResult, RuntimeState};
use sonora_app::AppError;
use sonora_core::{DriverDescriptor, ProviderConfig, ProviderSubtype, ProviderUpsert};
use std::collections::{BTreeMap, HashMap};
use tauri::State;

#[derive(Clone)]
pub(crate) enum QrSessionKind {
    OpenPkce { code_verifier: String },
    WebCookie { app: String },
}

#[derive(Clone)]
pub(crate) struct QrSession {
    provider_id: String,
    uid: String,
    time: i64,
    sign: String,
    kind: QrSessionKind,
    endpoints: sonora_storage::Pan115Endpoints,
    user_agent: String,
    created_at: std::time::Instant,
}

fn prune_expired_qr_sessions(map: &mut HashMap<String, QrSession>) {
    let max_age = std::time::Duration::from_secs(300);
    map.retain(|_, s| s.created_at.elapsed() < max_age);
}

#[derive(serde::Serialize)]
pub struct AuthBeginResult {
    session_id: Option<String>,
    auth_url: Option<String>,
    qr_payload: Option<String>,
    qr_image: Option<String>,
    instruction: Option<String>,
    state: Option<String>,
    expires_in: Option<u64>,
}

#[derive(serde::Serialize)]
pub struct AuthPollResult {
    status: String,
    ok: bool,
    provider: Option<ProviderConfig>,
    message: Option<String>,
}

#[derive(serde::Serialize)]
pub struct AuthCompleteResult {
    ok: bool,
    provider: Option<ProviderConfig>,
    message: Option<String>,
}

#[tauri::command]
pub fn providers_list(state: State<'_, RuntimeState>) -> CmdResult<Vec<ProviderConfig>> {
    state.core.providers_list()
}

#[tauri::command]
pub fn providers_describe(subtype: Option<ProviderSubtype>) -> Vec<DriverDescriptor> {
    sonora_app::catalog::descriptor_list(subtype)
}

#[tauri::command]
pub fn providers_create(
    state: State<'_, RuntimeState>,
    input: ProviderUpsert,
) -> CmdResult<ProviderConfig> {
    state.core.providers_create(input)
}

#[tauri::command]
pub fn providers_update(
    state: State<'_, RuntimeState>,
    id: String,
    input: ProviderUpsert,
) -> CmdResult<ProviderConfig> {
    state.core.providers_update(&id, input)
}

#[tauri::command]
pub fn providers_remove(state: State<'_, RuntimeState>, id: String) -> CmdResult<()> {
    state.core.providers_remove(&id)
}

#[tauri::command]
pub fn providers_set_enabled(
    state: State<'_, RuntimeState>,
    id: String,
    enabled: bool,
) -> CmdResult<ProviderConfig> {
    state.core.providers_set_enabled(&id, enabled)
}

#[tauri::command]
pub async fn providers_check(
    state: State<'_, RuntimeState>,
    id: String,
) -> CmdResult<ProviderConfig> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.providers_check(&id))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn providers_check_all(
    state: State<'_, RuntimeState>,
) -> CmdResult<Vec<ProviderConfig>> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.providers_check_all())
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub fn providers_save_secret(
    state: State<'_, RuntimeState>,
    provider_id: String,
    values: BTreeMap<String, String>,
) -> CmdResult<()> {
    state.core.providers_save_secret(&provider_id, values)
}

#[tauri::command]
pub fn providers_logout(state: State<'_, RuntimeState>, provider_id: String) -> CmdResult<()> {
    state.core.providers_logout(&provider_id)
}

#[tauri::command]
pub async fn providers_auth_begin(
    state: State<'_, RuntimeState>,
    provider_id: String,
    auth_mode: Option<String>,
    _subtype: Option<ProviderSubtype>,
    _config: Option<serde_json::Value>,
) -> CmdResult<AuthBeginResult> {
    let core = state.core.clone();
    let qr_sessions = state.qr_sessions.clone();
    tauri::async_runtime::spawn_blocking(move || -> CmdResult<AuthBeginResult> {
        let provider = core.get_provider(&provider_id)?;
        let mode = auth_mode.unwrap_or_else(|| "credentials".into());

        // 115 Open API PKCE QR login (preferred official flow).
        if provider.subtype == ProviderSubtype::Pan115 && mode == "open_qr" {
            let cfg = sonora_storage::Pan115Config::from_provider(&provider);
            let client_id = _config
                .as_ref()
                .and_then(|v| v.get("client_id"))
                .and_then(|v| v.as_str())
                .or_else(|| provider.config.get("client_id").and_then(|v| v.as_str()))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("100197849")
                .to_string();
            let transport = sonora_storage::default_transport()
                .map_err(|e| AppError::new(e.code(), e.to_string()))?;
            let qr = sonora_storage::pan115_open_auth_device_code(
                transport,
                &cfg.endpoints,
                &client_id,
                &cfg.user_agent,
            )
            .map_err(|e| AppError::new(e.code(), e.to_string()))?;
            let session_id = sonora_core::new_id();
            if let Ok(mut map) = qr_sessions.lock() {
                prune_expired_qr_sessions(&mut map);
                map.insert(
                    session_id.clone(),
                    QrSession {
                        provider_id,
                        uid: qr.uid,
                        time: qr.time,
                        sign: qr.sign,
                        kind: QrSessionKind::OpenPkce {
                            code_verifier: qr.code_verifier.to_string(),
                        },
                        endpoints: cfg.endpoints,
                        user_agent: cfg.user_agent,
                        created_at: std::time::Instant::now(),
                    },
                );
            }
            return Ok(AuthBeginResult {
                session_id: Some(session_id),
                auth_url: None,
                qr_payload: Some(qr.qrcode).filter(|s| !s.is_empty()),
                qr_image: qr.image_data_url,
                instruction: Some("请使用手机 115 App 扫码授权（115 Open 官方接口），确认后自动保存访问令牌并可选择目录。".into()),
                state: Some("pending".into()),
                expires_in: Some(180),
            });
        }

        // Legacy 115 web QR login (Cookie compatibility mode).
        if provider.subtype == ProviderSubtype::Pan115
            && (mode == "qr_login" || mode == "qr_token")
        {
            let cfg = sonora_storage::Pan115Config::from_provider(&provider);
            let transport = sonora_storage::default_transport()
                .map_err(|e| AppError::new(e.code(), e.to_string()))?;
            let token = sonora_storage::pan115_qr_token(
                transport,
                &cfg.endpoints,
                &cfg.qrcode_source,
                &cfg.user_agent,
            )
            .map_err(|e| AppError::new(e.code(), e.to_string()))?;
            let session_id = sonora_core::new_id();
            if let Ok(mut map) = qr_sessions.lock() {
                prune_expired_qr_sessions(&mut map);
                map.insert(
                    session_id.clone(),
                    QrSession {
                        provider_id,
                        uid: token.uid.clone(),
                        time: token.time,
                        sign: token.sign,
                        kind: QrSessionKind::WebCookie { app: cfg.qrcode_source },
                        endpoints: cfg.endpoints,
                        user_agent: cfg.user_agent,
                        created_at: std::time::Instant::now(),
                    },
                );
            }
            return Ok(AuthBeginResult {
                session_id: Some(session_id),
                auth_url: None,
                qr_payload: Some(token.qrcode).filter(|s| !s.is_empty()),
                qr_image: token.image_data_url,
                instruction: Some("请使用手机 115 App 扫描二维码并在手机上点击确认登录（Cookie 兼容模式）。".into()),
                state: Some("pending".into()),
                expires_in: Some(180),
            });
        }

        let instruction = match provider.subtype {
            ProviderSubtype::GoogleDrive => "在 Google Cloud 桌面端 OAuth 或 rclone 获取 Client ID / Client Secret / Refresh Token 后填入上方安全凭据栏；聆汐 · Linxi 不调用任何第三方令牌中转服务。",
            ProviderSubtype::Pan115 => "推荐切换为「扫码授权」直接用 115 App 扫码登录；也可在浏览器登录 115.com 后复制 Cookie 粘贴到上方。",
            ProviderSubtype::Tianyi => "天翼云盘直连协议开发中；推荐先用 CloudDrive2 / rclone 挂载后通过 WebDAV 接入。",
            ProviderSubtype::MobileCloud => "移动云盘直连协议开发中；推荐先用 CloudDrive2 / rclone 挂载后通过 WebDAV 接入。",
            ProviderSubtype::Quark => "登录 pan.quark.cn 后复制 Cookie 粘贴到上方；Cookie 仅进入本机加密保险库。",
            ProviderSubtype::Pan123 => "直接填写 123 云盘账号与密码即可；聆汐 · Linxi 会在本地换取令牌并加密保存。",
            ProviderSubtype::WebdavCloud | ProviderSubtype::WebdavNas => "填写服务地址、账号与密码即可（绿联 UGOS Pro 默认 HTTP 5005 / HTTPS 5006）。",
            ProviderSubtype::Smb | ProviderSubtype::SmbMounted => "在 Windows 映射网络驱动器（如 Z:\\）或直接输入 \\\\NAS的IP\\共享名，即可扫描播放。",
            ProviderSubtype::Local => "点击「浏览…」选择本机音乐目录即可，无需登录。",
        };
        Ok(AuthBeginResult {
            session_id: None,
            auth_url: None,
            qr_payload: None,
            qr_image: None,
            instruction: Some(instruction.into()),
            state: Some("awaiting_credentials".into()),
            expires_in: None,
        })
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn providers_auth_poll(
    state: State<'_, RuntimeState>,
    provider_id: String,
    session_id: String,
) -> CmdResult<AuthPollResult> {
    let core = state.core.clone();
    let qr_sessions = state.qr_sessions.clone();
    tauri::async_runtime::spawn_blocking(move || -> CmdResult<AuthPollResult> {
        let session = {
            let mut map = qr_sessions
                .lock()
                .map_err(|_| AppError::internal("qr session lock poisoned"))?;
            prune_expired_qr_sessions(&mut map);
            map.get(&session_id)
                .cloned()
                .ok_or_else(|| AppError::not_found("扫码会话已失效，请重新生成二维码"))?
        };
        if session.provider_id != provider_id {
            return Err(AppError::invalid("扫码会话与音源不匹配"));
        }
        let transport = sonora_storage::default_transport()
            .map_err(|e| AppError::new(e.code(), e.to_string()))?;
        let polled = sonora_storage::pan115_qr_status(
            transport,
            &session.endpoints,
            &session.uid,
            session.time,
            &session.sign,
            &session.user_agent,
        )
        .map_err(|e| AppError::new(e.code(), e.to_string()))?;

        match polled.status {
            2 => {
                let mut values = BTreeMap::new();
                let message = match &session.kind {
                    QrSessionKind::OpenPkce { code_verifier } => {
                        let tokens = sonora_storage::pan115_open_exchange_device_code(
                            transport,
                            &session.endpoints,
                            &session.uid,
                            code_verifier,
                            &session.user_agent,
                        )
                        .map_err(|e| AppError::new(e.code(), e.to_string()))?;
                        values.insert("access_token".to_string(), tokens.access_token.to_string());
                        if let Some(rt) = tokens.refresh_token {
                            values.insert("refresh_token".to_string(), rt.to_string());
                        }
                        "115 Open 扫码授权成功，令牌已加密保存"
                    }
                    QrSessionKind::WebCookie { app } => {
                        let mut tmp_secrets = BTreeMap::new();
                        tmp_secrets.insert("qrcode_token".to_string(), session.uid.clone());
                        let cfg = sonora_storage::Pan115Config {
                            page_size: 200,
                            limit_rate: 2.0,
                            qrcode_source: app.clone(),
                            root_id: "0".into(),
                            user_agent: session.user_agent.clone(),
                            endpoints: session.endpoints.clone(),
                            limiter_key: Some(format!("pan115:{provider_id}")),
                        };
                        let client =
                            sonora_storage::Pan115Client::new(transport.clone(), cfg, &tmp_secrets)
                                .map_err(|e| AppError::new(e.code(), e.to_string()))?;
                        let cookie = client
                            .exchange_qr_token()
                            .map_err(|e| AppError::new(e.code(), e.to_string()))?;
                        values.insert("cookie".to_string(), cookie.to_string());
                        "115 扫码登录成功，Cookie 已加密保存"
                    }
                };
                core.providers_save_secret(&provider_id, values)?;
                let _ = core.providers_mark_online(&provider_id);
                if let Ok(mut map) = qr_sessions.lock() {
                    map.remove(&session_id);
                }
                let updated = core.get_provider(&provider_id).ok();
                Ok(AuthPollResult {
                    status: "confirmed".into(),
                    ok: true,
                    provider: updated,
                    message: Some(message.into()),
                })
            }
            1 => Ok(AuthPollResult {
                status: "scanned".into(),
                ok: false,
                provider: None,
                message: Some(polled.message),
            }),
            -1 => {
                if let Ok(mut map) = qr_sessions.lock() {
                    map.remove(&session_id);
                }
                Ok(AuthPollResult {
                    status: "expired".into(),
                    ok: false,
                    provider: None,
                    message: Some(polled.message),
                })
            }
            -2 => {
                if let Ok(mut map) = qr_sessions.lock() {
                    map.remove(&session_id);
                }
                Ok(AuthPollResult {
                    status: "cancelled".into(),
                    ok: false,
                    provider: None,
                    message: Some(polled.message),
                })
            }
            _ => Ok(AuthPollResult {
                status: "waiting".into(),
                ok: false,
                provider: None,
                message: Some(polled.message),
            }),
        }
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn providers_list_dirs(
    state: State<'_, RuntimeState>,
    provider_id: String,
    remote_key: Option<String>,
    from_root: Option<bool>,
) -> CmdResult<Vec<sonora_storage::RemoteEntry>> {
    let core = state.core.clone();
    let key = remote_key.unwrap_or_default();
    let from_root = from_root.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        core.list_provider_dirs(&provider_id, &key, from_root)
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub fn providers_auth_complete(
    state: State<'_, RuntimeState>,
    provider_id: String,
    _session_id: Option<String>,
    _auth_url: Option<String>,
    code: Option<String>,
    _callback_url: Option<String>,
) -> CmdResult<AuthCompleteResult> {
    let provider = state.core.get_provider(&provider_id)?;
    if let Some(code) = code.filter(|s| !s.trim().is_empty()) {
        let mut values = BTreeMap::new();
        values.insert("authorization_code".to_string(), code);
        state.core.providers_save_secret(&provider_id, values)?;
        Ok(AuthCompleteResult {
            ok: true,
            provider: Some(provider),
            message: Some("授权码已加密保存，将在连接时由驱动兑换".into()),
        })
    } else {
        Ok(AuthCompleteResult {
            ok: false,
            provider: Some(provider),
            message: Some("请填写凭据表单；此流程没有可完成的待处理会话".into()),
        })
    }
}
