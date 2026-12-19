# Standard Library: Crypto

Hashing, encoding and random values, built on runtime builtins. No tool
providers or configuration needed.

```lumen
# SHA-256 of a string, as 64 lowercase hex characters.
pub cell sha256_hash(input: String) -> String
  let digest = string(sha256(input))
  return slice(digest, len("sha256:"), len(digest))
end

# Base64 encode a string.
pub cell base64_enc(input: String) -> String
  return string(base64_encode(input))
end

# Base64 decode to a string, or null when the input is not valid base64.
pub cell base64_dec(input: String) -> String | Null
  return base64_decode(input)
end

# A random UUID v4.
pub cell uuid_v4() -> String / {random}
  return string(uuid())
end

# Random integer in [min_val, max_val). Uses a fast, non-cryptographic
# generator: do not use it for secrets.
pub cell random_int_range(min_val: Int, max_val: Int) -> Int / {random}
  return random_int(min_val, max_val - 1)
end

# Random lowercase hex string from the operating system's secure generator
# (the random bits of UUID v4 values), suitable for salts and tokens.
pub cell random_hex(length: Int) -> String / {random}
  let mut result = ""
  while len(result) < length
    let id = replace(uuid_v4(), "-", "")
    # Skip the fixed version nibble (12) and the variant nibble (16).
    result = result + slice(id, 0, 12) + slice(id, 13, 16) + slice(id, 17, 32)
  end
  return slice(result, 0, length)
end

# Random alphanumeric string. Non-cryptographic, like random_int_range.
pub cell random_string(length: Int) -> String / {random}
  let chars = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"
  let mut result = ""
  let mut i = 0
  while i < length
    let idx = random_int_range(0, len(chars))
    result = result + slice(chars, idx, idx + 1)
    i = i + 1
  end
  return result
end

# Salted SHA-256 of a password. This is a fast hash, not a password KDF:
# do not use it to store real user passwords.
pub cell hash_password(password: String, salt: String) -> String
  return sha256_hash(salt + password)
end

# Check a password against a hash_password result.
pub cell verify_password(password: String, salt: String, hash_val: String) -> Bool
  return hash_password(password, salt) == hash_val
end

# Random salt of the given number of hex characters.
pub cell generate_salt(length: Int) -> String / {random}
  return random_hex(length)
end
```
