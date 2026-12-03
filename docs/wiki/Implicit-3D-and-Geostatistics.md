# 3D Implicit Geological Modeling, 3D Geostatistics & Cross-Platform Workstation Viewer

Palikoi's Round 3 Sprint 23 adds pure-Rust 3D subsurface structural modeling, 3D anisotropic geostatistics & Sequential Gaussian Simulation, and an interactive cross-platform offline HTML5 workstation viewer + complete macOS VoiceOver accessibility parity.

- [Frontier methods](Frontier-Methods.md) · [Structural geology](Structural-Geology.md) · [Exports & viewer](Exports.md) · [Agent integration](Agent-Integration.md)

---

## 1. 3D Implicit Geological Modeling (`palikoi section implicit-3d` & `palikoi section slice`)

MCP tools: `build_implicit_model_3d` (`palikoi-implicit-3d/1`), `slice_implicit_model_3d` (`palikoi-section-slice/1`)

- **Universal Hermite Cokriging (`src/implicit3d.rs`)**: Jointly interpolates stratigraphic `contacts`, `boreholes` (`collar_z_m - depth_m` picks), structural orientation gradients (`strike_deg` / `dip_direction_deg` + `dip_deg` + `polarity`), linear or quadratic polynomial drift (`drift_order: 1 | 2`), and fault discontinuities (`faults`) with a smooth Matérn-5/2 covariance kernel and variance volume.
- **Fault handling**: Supports both prescribed throws (`throw_m`) and automatic KKT estimation of hanging-wall potential jumps (`estimate_throw: true`), plus optional `influence_radius_m` tapering.
- **Isosurface & mesh export**: Deterministic 6-tetrahedra Marching Tetrahedra extracts edge-deduplicated watertight manifold triangles (`is_manifold`, consistent gradient-aligned triangle winding) exported simultaneously as JSON (`vertices_m`, `triangles`, `normals`), Wavefront OBJ (`obj_text`, `obj_sha256`), and glTF 2.0 metadata (`gltf_metadata`, `metadata_sha256`).
- **Oblique cross-section slicing (`section slice`)**: Evaluates the 3D scalar potential and standard deviation along any arbitrary horizontal `(start_xy_m -> end_xy_m)` azimuth and emits closed `interpreted_units` polygons directly consumable by `section gravity`, `section thermal`, and `section restore`, alongside `slice_svg`.
- **Analytical verification**: Noiseless dipping-plane, symmetric quadratic anticline, and step-faulted horizon controls recover exact elevations within `< 1e-3 m` and valid manifold meshes.

---

## 2. 3D Geostatistics & Sequential Gaussian Simulation (`palikoi spatial krige-3d`)

MCP tool: `run_geostatistics_3d` (`palikoi-krige-3d/1`)

- **Directional variography & nested 3D anisotropy (`src/spatial_stats/krige3d.rs`)**: Computes Matheron directional experimental semivariograms along arbitrary 3D `(azimuth_deg, dip_deg)` trends and evaluates nested `spherical`, `exponential`, `matern-3/2`, and `matern-5/2` structures rotated via `(azimuth_deg, dip_deg, plunge_deg)` ellipsoid ranges (`range_major_m`, `range_minor_m`, `range_vertical_m`).
- **Ordinary & Block 3D kriging**: Point ordinary kriging preserves exact interpolation (`< 1e-8` error at zero-nugget observations), while discretized block kriging (`mode: "block"`, `block_size_m`, `block_discretization`) computes support-reduced block variances.
- **Deterministic seeded SGS**: Normal Score Transform (`Acklam` rational `inv_norm_cdf`), seeded `SplitMix64` random path, local Simple Kriging neighborhood conditioning, back-transformation with smooth tail extrapolation, and voxelwise `p10`, `p50`, `p90`, `mean`, `std_dev`, `exceedance_probabilities`, and normal-score histogram diagnostics + `krige3d_svg`.

---

## 3. Cross-Platform Offline Workstation Viewer & macOS VoiceOver Parity

- **HTML5/Canvas offline workstation (`src/export/viewer.rs`, `src/export/viewer.html`)**: Preserves zero external dependencies and strict CSP (`default-src 'none'`), upgrading `palikoi project export-viewer` to replay all `src/research.rs` scientific receipts, embed & SHA-256-verify vector figures, and render interactive Canvas controls for:
  - Orbitable 3D implicit horizon meshes (horizon filter, drag/keyboard orbit, Lambertian shading),
  - Z-layer slicing of 3D kriged & SGS uncertainty/exceedance volumes,
  - Rotatable Schmidt/Wulff stereonets for structural and paleomagnetic receipts.
- **macOS VoiceOver audit**: Every native inspector window/panel (`basin_view`, `chart_view`, `diagram_view`, `geochronology_view`, `ingest_view`, `metamorphic_view`, `palette`, `quality_view`, `structural_view`, `study_controls`, `subsurface_view`, `terrain_view`, `thin_section`, `transect_view`) exposes explicit `AXImage`/`NSAccessibility` labels alongside an automated build-time coverage test in `src/native/study_accessibility.rs`.
