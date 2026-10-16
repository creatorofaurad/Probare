# 464_struct

`struct S { u8 a; u32 b; }` with natural alignment: b at offset 4 (3 bytes
padding). Field writes/reads via constant struct GEP indices => proved
(T8 spec test 5). Layout from `%struct.S = type { i8, i32 }`.
