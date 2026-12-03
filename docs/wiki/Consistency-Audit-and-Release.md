# Cross-Disciplinary Consistency Audit & Cold-Host Release Verification

Palikoi's Sprint 24 capabilities close the loop between domain-specific physical models, multi-domain hypothesis synthesis, manuscript prose/figure auditing, and cold-host reproducible verification.

## Cross-disciplinary consistency auditor (`palikoi research audit-consistency`)

Run `palikoi research audit-consistency INPUT.json [RESULT.json]` or the read-only MCP tool `audit_study_consistency` (`palikoi-consistency-audit/1`).

Accepts structured summaries or pinned Palikoi receipts (auto-routed by `format` and checked against `request_sha256` / `analysis_sha256`) across:

- `qa_report` (`palikoi-data-quality/1`)
- `geological_map` & `geochronology` (detrital MDA or weighted/York crystallization age)
- `pt_history` ($P$–$T$–$t$, dry vs. hydrous assumptions) & `thermochronology` (closure $T_c$ & cooling age)
- `section_restoration` (`palikoi-section-restoration/1`) & `gravity` (Bouguer slab residual $\Delta g = 2\pi G \Delta\rho \Delta z$)
- `paleomagnetism` (`palikoi-paleomag-directions/1`) & `plate_reconstruction` (EarthByte / APWP paleolatitude)
- `isotopes` ($\delta^{18}\mathrm{O}$ fluid–rock shift or water/rock ratio) vs. dry/hydrous petrology
- `structural` (`palikoi-paleostress/1` slip tendency $T_s$ vs. friction $\mu_s$) & `seismicity` / `geodesy`
- `thermal` surface heat flow vs. conductive $P$–$T$ gradient

Each evaluated check reports observed vs. expected values, propagated combined uncertainty, signed $z$-score and $|z|$ $\sigma$-separation:

1. `verified_agreements` ($|z| \le z_{\text{moderate}}$, default `2.0`): concordant domain constraints with provenance digests.
2. `quantitative_tensions` (`severity`: `"moderate"` for $2.0 < |z| \le 3.0$, `"major"` for $|z| > 3.0$): unmasked physical discrepancies (such as unreset low-$T$ chronometers older than peak metamorphism, Bouguer mass excess against balanced thickness, paleomagnetic inclination offset vs. EarthByte rotation, $\delta^{18}\mathrm{O}$ fluid infiltration vs. dry closed equilibria, sub-critical slip tendency on seismically active faults, or unresolved QA blockers).
3. `unmodeled_degrees_of_freedom` & `ranked_falsifiable_next_steps`: deterministic physical candidates sorted by descending $\sigma$-tension priority, pairing each tension with the exact discriminating measurement and Palikoi CLI/MCP workflow (`palikoi diffusion trajectory`, `palikoi section invert-potential`, `palikoi paleomag directions`, `palikoi isotopes stable`, `palikoi structural paleostress`, etc.).
4. `consistency_svg`: horizontal bar chart visualizing $|z|$ across all evaluated cross-disciplinary pairs.

## Manuscript synthesis & strict `verify-prose` audit (`palikoi-paper`)

Exporting `palikoi-consistency-audit/1` (or attaching `consistency_audit` + `consistency_audit_sha256` to any `palikoi-analysis-evidence/1` or `palikoi-paper-evidence/1` bundle) automatically adds:

- Native **Cross-Disciplinary Consistency & Open Tensions** section prose and tab-delimited Word/LaTeX/PDF tables summarizing verified agreements, quantitative tensions, and ranked falsifiable next steps.
- Multi-panel composite figures (`(a)`, `(b)`, ...) combining aligned Round 3 SVGs cleanly at 300 DPI PNG and vector PDF.
- Strict `verify-prose` verification across Round 3 physical units (`‰`, `m/s`, `m²/s`, `m³/s`, `nat`, `cm⁻²`, `atoms/g`, `yr⁻¹`, `nT`, `km/s`, `N·m`, `mm/yr`, `nstr/yr`, `σ`) and mandatory acknowledgement checks for every `quantitative_tensions` ID (preventing unmentioned or falsely harmonized tensions).

## Cold-host verification (`palikoi bundle verify`)

Run `palikoi bundle verify PATH [PACK...]` or the read-only MCP tool `verify_saved_bundle` to audit any saved Palikoi paper bundle directory, atlas/ingest pack, evidence JSON, or research receipt completely offline:

- Verifies `files_sha256` entries in `palikoi-paper-bundle/1` manifests with path-traversal protection.
- Verifies embedded `analysis_sha256`, `pinned_project_canonical_sha256`, `consistency_audit_sha256`, `geological_history_sha256`, `study_area_sha256`, `figures[*].svg_sha256`, and `request_sha256` pins.
- Replays all supported research receipts and packs deterministically offline and exits non-zero if any digest or replay diverges (`status: "failed"`).
- Run `python3 -B tools/verify_research_release.py` to execute the offline Round 1–3 build, workflow suite, HTML viewer check, paper evidence check, and `bundle verify` + tamper rejection suite in an isolated auto-cleaned workspace. [Agent Integration](Agent-Integration.md) · [Research Manuscripts](Research-Papers.md) · [Frontier Methods](Frontier-Methods.md)
