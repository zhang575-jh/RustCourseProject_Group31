use std::collections::HashMap;

use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use jsonwebtoken::{encode, decode, Header, Validation, EncodingKey, DecodingKey};
use parking_lot::RwLock;
use serde::{Serialize, Deserialize};
use uuid::Uuid;
use tracing::info;

/// JWT 声明
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Claims {
    pub sub: String,
    pub username: String,
    pub role: String,
    pub exp: usize,
    pub iat: usize,
}

/// 用户信息（内部存储，含密码哈希）
#[derive(Debug, Clone)]
pub struct User {
    pub id: String,
    pub username: String,
    pub password_hash: String,
    pub role: String,
    pub created_at: u64,
}

/// 用户信息（外部暴露，不含密码）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserInfo {
    pub id: String,
    pub username: String,
    pub role: String,
    pub created_at: u64,
}

/// 创建用户请求
#[derive(Debug, Deserialize)]
pub struct CreateUserRequest {
    pub username: String,
    pub password: String,
    pub role: Option<String>,
}

/// 修改密码请求
#[derive(Debug, Deserialize)]
pub struct ChangePasswordRequest {
    pub old_password: String,
    pub new_password: String,
}

/// 修改角色请求
#[allow(dead_code)]
#[derive(Debug, Deserialize)]
pub struct UpdateRoleRequest {
    pub role: String,
}

/// 认证状态管理
pub struct AuthState {
    pub users: RwLock<HashMap<String, User>>,
    jwt_secret: String,
}

impl AuthState {
    pub fn new() -> Self {
        let mut users = HashMap::new();
        let now = now_secs();

        // 管理员：admin / admin123
        let salt = SaltString::generate(&mut OsRng);
        let argon2 = Argon2::default();
        let password_hash = argon2
            .hash_password(b"admin123", &salt)
            .expect("密码哈希失败")
            .to_string();

        users.insert(
            "admin".to_string(),
            User {
                id: Uuid::new_v4().to_string(),
                username: "admin".to_string(),
                password_hash,
                role: "admin".to_string(),
                created_at: now,
            },
        );

        // 只读用户：viewer / viewer123
        let salt = SaltString::generate(&mut OsRng);
        let password_hash = argon2
            .hash_password(b"viewer123", &salt)
            .expect("密码哈希失败")
            .to_string();

        users.insert(
            "viewer".to_string(),
            User {
                id: Uuid::new_v4().to_string(),
                username: "viewer".to_string(),
                password_hash,
                role: "readonly".to_string(),
                created_at: now,
            },
        );

        Self {
            users: RwLock::new(users),
            jwt_secret: "kv-store-secret-key-change-in-production".to_string(),
        }
    }

    // ==================== 认证方法 ====================

    pub fn authenticate(&self, username: &str, password: &str) -> Option<String> {
        let users = self.users.read();
        let user = users.get(username)?;

        let parsed_hash = PasswordHash::new(&user.password_hash).ok()?;
        let argon2 = Argon2::default();

        if argon2
            .verify_password(password.as_bytes(), &parsed_hash)
            .is_ok()
        {
            let now = now_secs() as usize;

            let claims = Claims {
                sub: user.id.clone(),
                username: user.username.clone(),
                role: user.role.clone(),
                exp: now + 24 * 3600,
                iat: now,
            };

            let token = encode(
                &Header::default(),
                &claims,
                &EncodingKey::from_secret(self.jwt_secret.as_bytes()),
            )
            .ok()?;

            Some(token)
        } else {
            None
        }
    }

    pub fn validate_token(&self, token: &str) -> Option<Claims> {
        let token_data = decode::<Claims>(
            token,
            &DecodingKey::from_secret(self.jwt_secret.as_bytes()),
            &Validation::default(),
        )
        .ok()?;

        Some(token_data.claims)
    }

    // ==================== 用户管理方法 ====================

    /// 创建新用户
    pub fn create_user(&self, username: &str, password: &str, role: &str) -> Result<UserInfo, String> {
        let mut users = self.users.write();

        if users.contains_key(username) {
            return Err(format!("用户 '{}' 已存在", username));
        }

        let valid_roles = ["admin", "readonly", "user"];
        if !valid_roles.contains(&role) {
            return Err(format!("无效的角色 '{}'，有效角色: {:?}", role, valid_roles));
        }

        let salt = SaltString::generate(&mut OsRng);
        let argon2 = Argon2::default();
        let password_hash = argon2
            .hash_password(password.as_bytes(), &salt)
            .map_err(|e| format!("密码哈希失败: {}", e))?
            .to_string();

        let user = User {
            id: Uuid::new_v4().to_string(),
            username: username.to_string(),
            password_hash,
            role: role.to_string(),
            created_at: now_secs(),
        };

        let user_info = UserInfo {
            id: user.id.clone(),
            username: user.username.clone(),
            role: user.role.clone(),
            created_at: user.created_at,
        };

        users.insert(username.to_string(), user);
        info!("创建用户: {} (角色: {})", username, role);
        Ok(user_info)
    }

    /// 删除用户
    pub fn delete_user(&self, username: &str) -> Result<(), String> {
        if username == "admin" {
            return Err("不能删除内置 admin 用户".to_string());
        }

        let mut users = self.users.write();
        if users.remove(username).is_some() {
            info!("删除用户: {}", username);
            Ok(())
        } else {
            Err(format!("用户 '{}' 不存在", username))
        }
    }

    /// 修改用户密码
    pub fn change_password(&self, username: &str, old_password: &str, new_password: &str) -> Result<(), String> {
        let mut users = self.users.write();
        let user = users.get_mut(username).ok_or_else(|| format!("用户 '{}' 不存在", username))?;

        let parsed_hash = PasswordHash::new(&user.password_hash)
            .map_err(|e| format!("密码哈希解析失败: {}", e))?;
        let argon2 = Argon2::default();

        if argon2.verify_password(old_password.as_bytes(), &parsed_hash).is_err() {
            return Err("旧密码错误".to_string());
        }

        let salt = SaltString::generate(&mut OsRng);
        let new_hash = argon2
            .hash_password(new_password.as_bytes(), &salt)
            .map_err(|e| format!("密码哈希失败: {}", e))?
            .to_string();

        user.password_hash = new_hash;
        info!("用户 {} 修改密码", username);
        Ok(())
    }

    /// 修改用户角色
    pub fn update_role(&self, username: &str, new_role: &str) -> Result<(), String> {
        if username == "admin" {
            return Err("不能修改内置 admin 用户的角色".to_string());
        }

        let valid_roles = ["admin", "readonly", "user"];
        if !valid_roles.contains(&new_role) {
            return Err(format!("无效的角色 '{}'，有效角色: {:?}", new_role, valid_roles));
        }

        let mut users = self.users.write();
        let user = users.get_mut(username).ok_or_else(|| format!("用户 '{}' 不存在", username))?;

        let old_role = user.role.clone();
        user.role = new_role.to_string();
        info!("用户 {} 角色变更: {} -> {}", username, old_role, new_role);
        Ok(())
    }

    /// 列出所有用户
    pub fn list_users(&self) -> Vec<UserInfo> {
        self.users
            .read()
            .values()
            .map(|u| UserInfo {
                id: u.id.clone(),
                username: u.username.clone(),
                role: u.role.clone(),
                created_at: u.created_at,
            })
            .collect()
    }

    /// 获取单个用户信息
    pub fn get_user(&self, username: &str) -> Option<UserInfo> {
        self.users.read().get(username).map(|u| UserInfo {
            id: u.id.clone(),
            username: u.username.clone(),
            role: u.role.clone(),
            created_at: u.created_at,
        })
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}