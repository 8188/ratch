use aes_gcm::{
    aead::{Aead, KeyInit, OsRng},
    Aes256Gcm, Nonce,
};
use base64::{engine::general_purpose, Engine as _};
use crate::constants::DEFAULT_ENCRYPTION_KEY;

/// 获取加密密钥
/// 优先从环境变量 RATCH_ENCRYPTION_KEY 读取（64位十六进制字符串）
/// 如果未设置，则使用常量中的默认密钥
fn get_encryption_key() -> [u8; 32] {
    if let Ok(key_hex) = std::env::var("RATCH_ENCRYPTION_KEY") {
        if key_hex.len() == 64 {
            let mut key = [0u8; 32];
            // 尝试从十六进制字符串解码
            for i in 0..32 {
                if let Ok(byte) = u8::from_str_radix(&key_hex[i*2..i*2+2], 16) {
                    key[i] = byte;
                } else {
                    // 解码失败，使用默认密钥
                    return DEFAULT_ENCRYPTION_KEY;
                }
            }
            return key;
        }
    }
    DEFAULT_ENCRYPTION_KEY
}

/// 加密密码
pub fn encrypt_password(plaintext: &str) -> Result<String, String> {
    if plaintext.is_empty() {
        return Ok(String::new());
    }

    // 创建加密器
    let key = get_encryption_key();
    let cipher = Aes256Gcm::new(&key.into());

    // 生成随机 nonce (12字节)
    let nonce_bytes = generate_nonce();
    let nonce = Nonce::from_slice(&nonce_bytes);

    // 加密数据
    let ciphertext = cipher
        .encrypt(nonce, plaintext.as_bytes())
        .map_err(|e| format!("加密失败: {}", e))?;

    // 将 nonce 和密文合并后进行 base64 编码
    let mut result = nonce_bytes.to_vec();
    result.extend_from_slice(&ciphertext);
    
    Ok(general_purpose::STANDARD.encode(&result))
}

/// 解密密码
pub fn decrypt_password(ciphertext: &str) -> Result<String, String> {
    if ciphertext.is_empty() {
        return Ok(String::new());
    }

    // Base64 解码，如果不成功，假设这是明文密码（兼容手动修改文件的场景）
    let decoded = match general_purpose::STANDARD.decode(ciphertext) {
        Ok(data) => data,
        Err(_) => return Ok(ciphertext.to_string()),
    };

    // 检查长度（至少需要12字节nonce + 16字节tag）
    if decoded.len() < 28 {
        return Ok(ciphertext.to_string());
    }

    // 分离 nonce 和密文
    let (nonce_bytes, encrypted_data) = decoded.split_at(12);
    let nonce = Nonce::from_slice(nonce_bytes);

    // 创建解密器
    let key = get_encryption_key();
    let cipher = Aes256Gcm::new(&key.into());

    // 解密数据，由于解密失败可能说明这不是当前密钥加密的内容，也原样返回
    let plaintext = match cipher.decrypt(nonce, encrypted_data) {
        Ok(data) => data,
        Err(_) => return Ok(ciphertext.to_string()),
    };

    match String::from_utf8(plaintext) {
        Ok(s) => Ok(s),
        Err(_) => Ok(ciphertext.to_string()),
    }
}

/// 生成随机 nonce (12字节)
fn generate_nonce() -> [u8; 12] {
    use aes_gcm::aead::rand_core::RngCore;
    let mut nonce = [0u8; 12];
    OsRng.fill_bytes(&mut nonce);
    nonce
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_encrypt_decrypt() {
        let original = "test_password_123";
        let encrypted = encrypt_password(original).unwrap();
        let decrypted = decrypt_password(&encrypted).unwrap();
        assert_eq!(original, decrypted);
    }

    #[test]
    fn test_empty_password() {
        let encrypted = encrypt_password("").unwrap();
        assert_eq!(encrypted, "");
        let decrypted = decrypt_password("").unwrap();
        assert_eq!(decrypted, "");
    }

    #[test]
    fn test_different_encryptions() {
        let password = "same_password";
        let encrypted1 = encrypt_password(password).unwrap();
        let encrypted2 = encrypt_password(password).unwrap();
        // 由于使用随机nonce，相同明文的两次加密结果应该不同
        assert_ne!(encrypted1, encrypted2);
        // 但解密后应该相同
        assert_eq!(decrypt_password(&encrypted1).unwrap(), password);
        assert_eq!(decrypt_password(&encrypted2).unwrap(), password);
    }
}
