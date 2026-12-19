# std.crypto

SHA-256, base64 and random values using runtime builtins.

- `random_int_range` and `random_string` use a fast generator that is **not** cryptographically secure.
- `random_hex` and `generate_salt` draw from the operating system (via UUID v4).
- `hash_password` is a single salted SHA-256, not a password KDF. Do not use it for real user passwords.
- Random cells declare `/ {random}`.

```lumen
import std.crypto: sha256_hash
```

## API

| Signature | Notes |
|---|---|
| `cell sha256_hash(input: String) -> String` | SHA-256 of a string, as 64 lowercase hex characters. |
| `cell base64_enc(input: String) -> String` | Base64 encode a string. |
| `cell base64_dec(input: String) -> String \| Null` | Base64 decode to a string, or null when the input is not valid base64. |
| `cell uuid_v4() -> String / {random}` | A random UUID v4. |
| `cell random_int_range(min_val: Int, max_val: Int) -> Int / {random}` | Random integer in [min_val, max_val). Uses a fast, non-cryptographic generator: do not use it for secrets. |
| `cell random_hex(length: Int) -> String / {random}` | Random lowercase hex string from the operating system's secure generator (the random bits of UUID v4 values), suitable for salts and tokens. |
| `cell random_string(length: Int) -> String / {random}` | Random alphanumeric string. Non-cryptographic, like random_int_range. |
| `cell hash_password(password: String, salt: String) -> String` | Salted SHA-256 of a password. This is a fast hash, not a password KDF: do not use it to store real user passwords. |
| `cell verify_password(password: String, salt: String, hash_val: String) -> Bool` | Check a password against a hash_password result. |
| `cell generate_salt(length: Int) -> String / {random}` | Random salt of the given number of hex characters. |

Behaviour tests: [`../tests/crypto_test.lm.md`](../tests/crypto_test.lm.md).
