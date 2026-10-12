# Approved Solver Manifest Verification

**Date:** 2026-10-13  
**Auditor:** Charles & Yelena  

The following solver binaries are verified on this system as native ELF 64-bit executables, matching the exact version strings approved in `crates/probare-driver/src/manifest.rs`.

> [!NOTE]
> SHA-256 hashes are recorded for auditability and verification evidence. Hashes are not yet enforced in code (planned for a later task; version substring matching is enforced by `is_version_approved`).

---

## 1. Z3 Theorem Prover

- **Path:** `/home/charles/.local/bin/z3`
- **SHA-256:** `b4e0b3483ce37817230b20d6cad48390eb6a3aefde1d93342ad6dc763f24bc23`
- **Binary Type (`file` output):**
  ```
  ELF 64-bit LSB pie executable, x86-64, version 1 (GNU/Linux), dynamically linked, interpreter /lib64/ld-linux-x86-64.so.2, BuildID[sha1]=283b512ca584c37b7e2e0c8a8f2d5f9b11ecc6a2, for GNU/Linux 3.2.0, not stripped
  ```
- **Raw `z3 --version` Output:**
  ```
  Z3 version 5.1.0 - 64 bit
  ```
- **Approved String in Manifest:** `"Z3 version 5.1.0 - 64 bit"`

---

## 2. cvc5 SMT Solver

- **Path:** `/home/charles/.local/bin/cvc5`
- **SHA-256:** `6aecddf466552b83bb5883756c7955e0c9d5ddcc6d7f45b48c2f6e06a741b102`
- **Binary Type (`file` output):**
  ```
  ELF 64-bit LSB executable, x86-64, version 1 (GNU/Linux), statically linked, for GNU/Linux 3.2.0, BuildID[sha1]=63f0dee2fb90e2e9d1e4c10ae86f34ad7286dbe3, stripped
  ```
- **Raw `cvc5 --version` Output (first line):**
  ```
  cvc5 1.4.2 [git 282d5e0 on branch HEAD]
  ```
- **Approved String in Manifest:** `"cvc5 1.4.2 [git 282d5e0 on branch HEAD]"`
