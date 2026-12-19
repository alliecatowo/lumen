# Tests: crypto

```lumen
import std.crypto: sha256_hash, base64_enc, base64_dec, uuid_v4, random_int_range, random_hex, random_string, hash_password, verify_password, generate_salt

cell test_hash_and_base64()
  assert_eq(sha256_hash("abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
  assert_eq(base64_enc("lumen"), "bHVtZW4=")
  assert_eq(base64_dec("bHVtZW4="), "lumen")
  assert_eq(base64_dec("!!!"), null)
end

cell test_random_values() / {random}
  assert_eq(len(uuid_v4()), 36)
  assert(uuid_v4() != uuid_v4(), "uuids differ")
  assert_eq(random_int_range(5, 6), 5)
  assert_eq(len(random_hex(70)), 70)
  assert_eq(len(regex_find_all("^[0-9a-f]+$", random_hex(70))), 1)
  assert(random_hex(32) != random_hex(32), "hex differs")
  assert_eq(len(random_string(12)), 12)
  assert_eq(len(generate_salt(16)), 16)
end

cell test_password_round_trip()
  let h = hash_password("secret", "salt")
  assert(verify_password("secret", "salt", h), "right password")
  assert(not verify_password("wrong", "salt", h), "wrong password")
end
```
