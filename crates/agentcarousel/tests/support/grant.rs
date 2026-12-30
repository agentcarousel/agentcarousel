//! Explicit permission for a disposable synthetic store.
pub fn synthetic(path: &std::path::Path) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            path.parent().unwrap(),
            std::fs::Permissions::from_mode(0o700),
        )
        .unwrap();
    }
    use sha2::{Digest, Sha256};
    serde_json::json!({"purpose":"local-diagnostics","destination":path,"expires_unix":chrono::Utc::now().timestamp()+300,
        "fields":["timing","tokens","settings","grid","digest"],
        "alias":{"model_sha256":Sha256::digest(b"example:small").iter().map(|b|format!("{b:02x}")).collect::<String>(),"name":"model-1234567890abcdef"}
    }).to_string()
}
