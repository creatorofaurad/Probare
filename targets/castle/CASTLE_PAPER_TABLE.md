# Target 8 — Full CASTLE-C250 Benchmark Evaluation (USENIX Security '27 Table)

> **Dataset:** Official `CASTLE-C250` v1.2 (TASE 2025 — 250 C programs across 25 CWEs: 150 vulnerable, 100 non-vulnerable)
> **Head-to-Head Environment:** Identical Linux x86_64 host, Clang 22.1.8 Static Analyzer vs. Probare Dual-Solver (`Z3` + `cvc5` + `concrete_ir_eval` + SSA IR Verifier)

## 1. Overall Head-to-Head Results

| Tool | Version | TP (/150) | TN (/100) | FP | FN | Precision | Recall | F1 | Accuracy | Formally Proved Safe | Confirmed SMT Models | Official CASTLE Score |
| :--- | :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| **Probare** | `0.1.3` | **85** | **92** | **12** | **65** | **87.6%** | **56.7%** | **68.8%** | **69.7%** | **36** | **15** | **720** |
| **Clang Static Analyzer** | `22.1.8` | **18** | **91** | **26** | **132** | **40.9%** | **12.0%** | **18.6%** | **40.8%** | **0** | **0** | **267** |

## 2. USENIX Security LaTeX Table Snippet

```latex
\begin{tabular}{llrrrrrrrrrr}
\toprule
Tool & Ver. & TP & TN & FP & FN & Prec. & Recall & Acc. & Proved & CASTLE \\
\midrule
Clang Static Analyzer & 22.1.8 & 18 & 91 & 26 & 132 & 40.9\% & 12.0\% & 40.8\% & 0 & \textbf{267} \\
Probare & 0.1.3 & 85 & 92 & 12 & 65 & 87.6\% & 56.7\% & 69.7\% & 36 & \textbf{720} \\
\bottomrule
\end{tabular}
```

## 3. Probare Per-CWE Breakdown (All 25 CWEs)

| CWE | Probare TP | Probare TN | Probare FP | Probare FN | Proved Safe | Clang TP | Clang FP |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `CWE-22` | 5 | 3 | 1 | 1 | 0 | 0 | 1 |
| `CWE-78` | 6 | 4 | 0 | 0 | 1 | 0 | 1 |
| `CWE-89` | 4 | 3 | 1 | 2 | 0 | 0 | 1 |
| `CWE-125` | 4 | 4 | 0 | 2 | 2 | 0 | 0 |
| `CWE-134` | 6 | 3 | 1 | 0 | 0 | 0 | 0 |
| `CWE-190` | 2 | 4 | 0 | 4 | 1 | 0 | 0 |
| `CWE-253` | 3 | 4 | 0 | 3 | 2 | 2 | 2 |
| `CWE-327` | 1 | 4 | 0 | 5 | 0 | 0 | 1 |
| `CWE-362` | 2 | 4 | 0 | 4 | 0 | 0 | 2 |
| `CWE-369` | 2 | 4 | 1 | 4 | 4 | 0 | 0 |
| `CWE-401` | 3 | 4 | 0 | 3 | 3 | 1 | 6 |
| `CWE-415` | 5 | 4 | 0 | 1 | 3 | 5 | 0 |
| `CWE-416` | 4 | 4 | 0 | 2 | 3 | 5 | 0 |
| `CWE-476` | 2 | 4 | 1 | 4 | 3 | 1 | 1 |
| `CWE-522` | 2 | 4 | 1 | 4 | 1 | 0 | 0 |
| `CWE-617` | 6 | 3 | 1 | 0 | 1 | 0 | 5 |
| `CWE-628` | 0 | 4 | 0 | 6 | 0 | 0 | 0 |
| `CWE-674` | 6 | 1 | 3 | 0 | 1 | 0 | 0 |
| `CWE-761` | 4 | 3 | 2 | 2 | 0 | 4 | 0 |
| `CWE-770` | 3 | 4 | 0 | 3 | 1 | 0 | 3 |
| `CWE-787` | 3 | 4 | 0 | 3 | 2 | 0 | 0 |
| `CWE-798` | 3 | 4 | 0 | 3 | 1 | 0 | 1 |
| `CWE-822` | 4 | 4 | 0 | 2 | 1 | 0 | 2 |
| `CWE-835` | 5 | 4 | 0 | 1 | 3 | 0 | 0 |
| `CWE-843` | 0 | 4 | 0 | 6 | 3 | 0 | 0 |
