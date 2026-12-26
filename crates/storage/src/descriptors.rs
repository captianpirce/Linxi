//! UI-facing driver metadata.
//!
//! Endpoint and field names were checked against the OpenList driver sources
//! (see each `openlist_reference`). A descriptor describes how a provider is
//! configured; it is not a claim that a proprietary login or content API has
//! been verified against a live account. Capability lists only contain
//! operations implemented by this crate.

use sonora_core::{DriverDescriptor, DriverField, ProviderSubtype};

const OPENLIST: &str = "https://github.com/OpenListTeam/OpenList/tree/main/drivers/";

#[allow(clippy::too_many_arguments)]
fn field(
    key: &str,
    label: &str,
    kind: &str,
    required: bool,
    secret: bool,
    default_value: Option<&str>,
    options: &[&str],
    help: &str,
) -> DriverField {
    DriverField {
        key: key.into(),
        label: label.into(),
        kind: kind.into(),
        required,
        secret,
        default_value: default_value.map(str::to_string),
        options: options.iter().map(|s| (*s).to_string()).collect(),
        help: help.into(),
    }
}

fn text(
    key: &str,
    label: &str,
    required: bool,
    default_value: Option<&str>,
    help: &str,
) -> DriverField {
    field(
        key,
        label,
        "text",
        required,
        false,
        default_value,
        &[],
        help,
    )
}

fn secret(key: &str, label: &str, required: bool, help: &str) -> DriverField {
    field(key, label, "password", required, true, None, &[], help)
}

fn select(
    key: &str,
    label: &str,
    default_value: &str,
    options: &[&str],
    help: &str,
) -> DriverField {
    field(
        key,
        label,
        "select",
        false,
        false,
        Some(default_value),
        options,
        help,
    )
}

fn number(key: &str, label: &str, default_value: &str, help: &str) -> DriverField {
    field(
        key,
        label,
        "number",
        false,
        false,
        Some(default_value),
        &[],
        help,
    )
}

fn caps(names: &[&str]) -> Vec<String> {
    names.iter().map(|s| (*s).to_string()).collect()
}

/// Descriptor for one provider subtype.
pub fn descriptor(subtype: ProviderSubtype) -> DriverDescriptor {
    let mut descriptor = match subtype {
        ProviderSubtype::Local => DriverDescriptor {
            subtype,
            display_name: "本地文件夹".into(),
            category: subtype.category(),
            openlist_reference: format!("{OPENLIST}local"),
            auth_modes: caps(&["none"]),
            fields: vec![
                text("path", "文件夹路径", true, None, "本机目录的绝对路径；相对路径以应用进程的当前目录为基准。"),
            ],
            capabilities: caps(&["read", "list", "range", "seek", "test"]),
        },
        ProviderSubtype::Smb => DriverDescriptor {
            subtype,
            display_name: "SMB（原生直连）".into(),
            category: subtype.category(),
            openlist_reference: format!("{OPENLIST}smb"),
            auth_modes: caps(&["password"]),
            fields: vec![
                text("host", "服务器", true, None, "SMB 服务器主机名或 IP。"),
                number("port", "端口", "445", "TCP 端口，通常为 445。"),
                text("share", "共享名", true, None, "SMB share 名称，不含 smb:// 前缀。"),
                text("root_path", "根目录", false, Some("/"), "共享内的相对起点。"),
                text("username", "用户名", false, None, "域账号可以写成 DOMAIN\\user。"),
                secret("password", "密码", false, "仅保存在凭据库中。"),
                text("domain", "域", false, None, "可选的工作组或域。"),
            ],
            // Native SMB2/3 is not implemented. Do not advertise read access
            // that would make a UI offer it as a working transport.
            capabilities: Vec::new(),
        },
        ProviderSubtype::SmbMounted => DriverDescriptor {
            subtype,
            display_name: "SMB 已挂载目录".into(),
            category: subtype.category(),
            openlist_reference: format!("{OPENLIST}smb"),
            auth_modes: caps(&["none", "os_credentials"]),
            fields: vec![
                text("mount_path", "挂载路径", true, None, "由操作系统挂载的 UNC 或盘符路径，例如 Z:\\ 或 \\\\nas\\music。"),
            ],
            capabilities: caps(&["read", "list", "range", "seek", "test"]),
        },
        ProviderSubtype::WebdavNas | ProviderSubtype::WebdavCloud => DriverDescriptor {
            subtype,
            display_name: if subtype == ProviderSubtype::WebdavNas {
                "WebDAV（NAS）".into()
            } else {
                "WebDAV（云端）".into()
            },
            category: subtype.category(),
            openlist_reference: format!("{OPENLIST}webdav"),
            auth_modes: caps(&["basic", "bearer", "anonymous"]),
            fields: vec![
                text("base_url", "服务地址", true, None, "包含协议与端口的 WebDAV 根地址，例如 https://nas.example/dav。"),
                text("root_path", "远程根目录", false, Some("/"), "附加到 base_url 之后的目录前缀。"),
                text("username", "用户名", false, None, "Basic 认证用户名；与密码一起保存在凭据库中。"),
                secret("password", "密码", false, "Basic 认证密码；不会写入公开配置。"),
                secret("bearer_token", "Bearer 令牌", false, "非空时优先于 Basic 认证。"),
            ],
            capabilities: caps(&["read", "list", "range", "seek", "test", "stat", "write", "etag"]),
        },
        ProviderSubtype::Pan115 => DriverDescriptor {
            subtype,
            display_name: "115 网盘".into(),
            category: subtype.category(),
            openlist_reference: format!("{OPENLIST}115"),
            auth_modes: caps(&["open_qr", "open_token", "cookie", "qr_login"]),
            fields: vec![
                text("client_id", "115 Open AppID (client_id)", false, Some("100197849"), "可从内置应用接口（QMediaSync / OpenList / MoviePilot / CloudDrive 等）一键选择，或填写自建 115 开放平台 AppID。"),
                number("page_size", "每页数量", "200", "列表分页大小；115 Open 推荐 100–200，避免触发频控。"),
                number("limit_rate", "请求速率（次/秒）", "2", "全局限速；0 表示不等待。"),
                select("qrcode_source", "网页版扫码设备类型", "web", &["web", "android", "ios", "tv", "alipaymini", "wechatmini", "qandroid"], "仅「网页版扫码」Cookie 兼容模式使用。"),
                text("user_agent", "User-Agent", false, None, "可选的客户端 UA。"),
                text("api_base", "API 根地址（高级）", false, Some("https://webapi.115.com"), "可选覆盖 Cookie 模式 https://webapi.115.com。"),
                text("auth_base", "认证根地址（高级）", false, Some("https://passportapi.115.com"), "可选覆盖 https://passportapi.115.com。"),
                text("download_base", "下载解析地址（高级）", false, Some("https://proapi.115.com"), "可选覆盖 https://proapi.115.com。"),
            ],
            capabilities: caps(&["read", "list", "seek", "test", "refresh_link", "pagination", "rate_limit", "qr_token_exchange"]),
        },
        ProviderSubtype::Quark => DriverDescriptor {
            subtype,
            display_name: "夸克网盘".into(),
            category: subtype.category(),
            openlist_reference: format!("{OPENLIST}quark_uc"),
            auth_modes: caps(&["cookie"]),
            fields: vec![
                text("api_base", "API 根地址（高级）", false, Some("https://drive.quark.cn/1/clouddrive"), "可选覆盖夸克云盘 API 根地址。"),
                text("referer", "Referer", false, Some("https://pan.quark.cn"), "部分下载地址要求匹配的 Referer。"),
                text("user_agent", "User-Agent", false, None, "可选的 quark-cloud-drive UA。"),
            ],
            capabilities: caps(&["read", "list", "seek", "test", "refresh_link", "pagination"]),
        },
        ProviderSubtype::Tianyi => DriverDescriptor {
            subtype,
            display_name: "天翼云盘（189 PC）".into(),
            category: subtype.category(),
            openlist_reference: format!("{OPENLIST}189pc"),
            auth_modes: caps(&["password", "access_token", "refresh_token", "device_id"]),
            fields: vec![
                select("type", "空间类型", "personal", &["personal", "family"], "个人云或家庭云。"),
                text("family_id", "家庭云 ID", false, None, "家庭云空间需要。"),
                text("root_id", "根目录 ID", false, Some("-11"), "默认从个人云根目录开始。"),
                text("username", "账号", false, None, "参考字段；密码登录完整流程尚未实现。"),
            ],
            // Fill these with entry 0 defaults in the normalization pass below.
            capabilities: Vec::new(),
        },
        ProviderSubtype::Pan123 => DriverDescriptor {
            subtype,
            display_name: "123 云盘".into(),
            category: subtype.category(),
            openlist_reference: format!("{OPENLIST}123"),
            auth_modes: caps(&["password", "access_token"]),
            fields: vec![
                text("username", "账号", false, None, "邮箱或手机号；仅在未提供 access_token 时用于登录。"),
                select("platform", "平台请求头", "web", &["web", "pc"], "发送在 platform 请求头中。"),
                text("root_id", "根目录 ID", false, Some("0"), "123 云盘根目录为 0。"),
                text("api_base", "API 根地址（高级）", false, Some("https://yun.123pan.com/b/api"), "123 云盘主 API 根地址。"),
                text("login_base", "登录根地址（高级）", false, Some("https://login.123pan.com/api"), "123 云盘登录 API 根地址。"),
            ],
            capabilities: caps(&["read", "list", "seek", "test", "refresh_link", "pagination", "signed_query"]),
        },
        ProviderSubtype::MobileCloud => DriverDescriptor {
            subtype,
            display_name: "中国移动云盘（139）".into(),
            category: subtype.category(),
            openlist_reference: format!("{OPENLIST}139"),
            auth_modes: caps(&["authorization", "password", "sms_code", "mail_cookies"]),
            fields: vec![
                select("type", "空间类型", "personal_new", &["personal_new", "family", "group", "personal", "share"], "移动云盘空间类型。"),
                text("root_id", "根目录 ID", false, None, "可选的目录起点。"),
                text("cloud_id", "云 ID", false, None, "家庭云或群组云需要。"),
                text("username", "账号", false, None, "手机号或邮箱；密码登录完整流程尚未实现。"),
            ],
            capabilities: Vec::new(),
        },
        ProviderSubtype::GoogleDrive => DriverDescriptor {
            subtype,
            display_name: "Google Drive".into(),
            category: subtype.category(),
            openlist_reference: format!("{OPENLIST}google_drive"),
            auth_modes: caps(&["oauth_refresh_token", "access_token"]),
            fields: vec![
                text("client_id", "OAuth Client ID", false, None, "Google OAuth 桌面/Web 客户端 ID；仅使用 access_token 时可不填，刷新令牌时必须填写。"),
                text("root_id", "根目录 ID", false, Some("root"), "默认 root，也可填共享盘或文件夹 ID。"),
                text("order_by", "排序字段", false, None, "例如 folder,name,modifiedTime。"),
                select("order_direction", "排序方向", "desc", &["asc", "desc"], "与 order_by 配合使用。"),
                text("token_url", "令牌地址（高级）", false, Some("https://www.googleapis.com/oauth2/v4/token"), "可覆盖 OAuth 刷新端点。"),
                text("drive_api_base", "Drive API 根地址（高级）", false, Some("https://www.googleapis.com/drive/v3"), "可覆盖 Drive v3 端点。"),
            ],
            capabilities: caps(&["read", "list", "seek", "test", "refresh_link", "oauth_refresh", "pagination"]),
        },
    };

    // Secret field metadata is kept in a separate match so credentials never
    // sit in the public config defaults.
    match subtype {
        ProviderSubtype::Tianyi => {
            descriptor.fields.extend([
                secret(
                    "password",
                    "密码",
                    false,
                    "参考字段；只存入凭据库。",
                ),
                secret(
                    "access_token",
                    "访问令牌",
                    false,
                    "可选的已有会话访问令牌；完整签名会话流程尚未实现。",
                ),
                secret(
                    "refresh_token",
                    "刷新令牌",
                    false,
                    "参考字段；只存入凭据库。",
                ),
                secret(
                    "device_id",
                    "设备 ID（DEVICEID）",
                    false,
                    "二次设备验证后签发的标识。",
                ),
            ]);
        }
        ProviderSubtype::MobileCloud => {
            descriptor.fields.extend([
                secret(
                    "authorization",
                    "Authorization",
                    false,
                    "移动云盘完整 Authorization 值；只存入凭据库。",
                ),
                secret(
                    "password",
                    "密码",
                    false,
                    "参考字段；只存入凭据库。",
                ),
                secret(
                    "sms_code",
                    "短信验证码",
                    false,
                    "参考字段；只存入凭据库。",
                ),
                secret(
                    "mail_cookies",
                    "邮件 Cookie",
                    false,
                    "参考字段；只存入凭据库。",
                ),
            ]);
        }
        ProviderSubtype::GoogleDrive => {
            descriptor.fields.extend([
                secret(
                    "client_secret",
                    "OAuth Client Secret",
                    false,
                    "与 client_id、refresh_token 一起刷新访问令牌。",
                ),
                secret(
                    "refresh_token",
                    "Refresh Token",
                    false,
                    "离线访问授权得到的刷新令牌。",
                ),
                secret(
                    "access_token",
                    "Access Token（可选）",
                    false,
                    "已有短期令牌；过期后会用刷新令牌更新。",
                ),
            ]);
        }
        _ => {}
    }
    descriptor
}

/// All descriptors, in a stable order suitable for a settings UI.
pub fn descriptors() -> Vec<DriverDescriptor> {
    [
        ProviderSubtype::Local,
        ProviderSubtype::Smb,
        ProviderSubtype::SmbMounted,
        ProviderSubtype::WebdavNas,
        ProviderSubtype::Pan115,
        ProviderSubtype::Quark,
        ProviderSubtype::Tianyi,
        ProviderSubtype::Pan123,
        ProviderSubtype::MobileCloud,
        ProviderSubtype::GoogleDrive,
        ProviderSubtype::WebdavCloud,
    ]
    .into_iter()
    .map(descriptor)
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_subtype_is_described_with_openlist_reference_and_fields() {
        let all = descriptors();
        assert_eq!(all.len(), 11);
        for subtype in [
            ProviderSubtype::Local,
            ProviderSubtype::Smb,
            ProviderSubtype::SmbMounted,
            ProviderSubtype::WebdavNas,
            ProviderSubtype::Pan115,
            ProviderSubtype::Quark,
            ProviderSubtype::Tianyi,
            ProviderSubtype::Pan123,
            ProviderSubtype::MobileCloud,
            ProviderSubtype::GoogleDrive,
            ProviderSubtype::WebdavCloud,
        ] {
            let item = descriptor(subtype);
            assert_eq!(item.subtype, subtype);
            assert!(!item.display_name.is_empty());
            assert!(item
                .openlist_reference
                .starts_with("https://github.com/OpenListTeam/OpenList/"));
            assert!(!item.fields.is_empty());
            assert!(!item.auth_modes.is_empty());
            for field in &item.fields {
                if field.secret {
                    assert!(
                        field.default_value.is_none(),
                        "secret defaults must be empty"
                    );
                }
            }
        }
    }

    #[test]
    fn incomplete_native_drivers_do_not_advertise_read_capability() {
        for subtype in [
            ProviderSubtype::Smb,
            ProviderSubtype::Tianyi,
            ProviderSubtype::MobileCloud,
        ] {
            let descriptor = descriptor(subtype);
            assert!(!descriptor
                .capabilities
                .iter()
                .any(|c| c == "read" || c == "list"));
        }
    }
}
