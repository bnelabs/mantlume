# Earth plate reconstruction

Open **Data sources → Browse atlas packs → EarthByte · Global plate reconstruction** and add the extracted `earth-zahirovic-2022` folder. The atlas opens the plate reconstruction, and **Plate reconstruction** switches between it and the geographic atlas. The interactive globe displays resolved boundaries from 0 to 410 Ma. Drag the timeline, click an ICS period, or select the age button to enter an exact whole-Ma frame. The inspector shows counts of plates, deformation networks and resolved segments. Use the legend to toggle subduction zones, mid-ocean ridges and the remaining source boundary types. **Frame provenance** opens a selectable report with model and source identifiers, input hashes, age and geometry summaries.

## Product and scientific scope

The source is the EarthByte global plate model associated with Zahirovic et al. (2022), dataset release **3.0**. Palikoi uses its optimized mantle reference frame, anchored at plate **0**. The catalog quotes the publisher's 0–410 Ma coverage. The publication and the dataset identify the inputs and discuss uncertainties in the mantle reference frame. The derived model pack uses the publisher's CC BY 4.0 data terms. [Paper](https://doi.org/10.1002/gdj3.146) · [Versioned data release](https://doi.org/10.5281/zenodo.14188878) · [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)

| Input | Treatment |
| --- | --- |
| `CombinedRotations.rot` | Read enabled samples through PyGPlates 1.0.0. Keep the moving and fixed plate IDs, age in Ma, the Euler pole and signed rotation angle in degrees. |
| `Feature_Geometries.gpml`, `Plate_Boundaries.gpml`, active and inactive deforming networks | Resolve a topology at each whole Ma in PyGPlates. Store the closed boundaries and deformation-network polygons, all rings, shared boundary segments, source feature IDs and types, plate IDs, and left-side and orientation flags for adjacency. |
| Published present-day static polygons | Independently select the plates for the four verification coordinates. CLI and MCP requests use an explicit plate ID. |
| ICS 2026/06 time chart | Supplies the geologic period and stage labels at the chosen frame. [Chart integration](Geological-Timescale.md) |

Palikoi applies native spherical quaternion interpolation between finite poles and composes the resulting rotations along the moving-to-fixed plate chain. For nearly coincident pole rotations it reproduces the younger-pole behavior measured in PyGPlates 1.0.0. Preparation records which sequence matches the reference tree at each of 485 age cuts and in the open intervals between them. The cuts include plate handoffs and competing pole intervals. Output includes the chain, source sequence numbers, the enclosing pole ages and the original point fields. A missing path is returned as `no_rotation_path`. The Rust runtime uses the prepared files offline. [PyGPlates finite rotation reference](https://www.gplates.org/docs/pygplates/generated/pygplates.FiniteRotation.html)

Topology slices are precomputed with a one-million-year interval. Point queries support fractional Ma via the finite rotations. The globe displays oceanic and continental plate boundaries on a reference sphere. Geological coastlines, rock units, deformation of individual samples and paleoelevation each require their own observations and reconstruction method. Keep source capture coordinates for specimen joins in scientific projects. Use modeled positions for model-dependent hypotheses. [PyGPlates topologies](https://www.gplates.org/docs/pygplates/generated/pygplates.resolve_topologies.html)

## Reproduce and verify

Download `PlateMotionModel_and_GeometryFiles.zip` from the dataset's versioned record. Its SHA-256 is `a7dafd1c2ca46926bea5a31e58c3f6cad53692744738eedfd9fcf2a1bde31f9e`. Use a preparation environment with Python 3.12 and PyGPlates 1.0.0. The output folder must be new. The manifest pins the publisher archive, each upstream input, the normalized rotation and routing tables, and all 411 topology files.

```sh
python3 -B tools/prepare_plate_reconstruction.py /path/to/PlateMotionModel_and_GeometryFiles.zip /tmp/earth-zahirovic-2022
palikoi atlas verify /tmp/earth-zahirovic-2022 --preset earth-zahirovic-2022
palikoi atlas reconstruct /tmp/earth-zahirovic-2022 examples/plate-reconstruction-points.json
palikoi atlas plate-topology /tmp/earth-zahirovic-2022 120 --geometry
python3 -B tools/validate_plate_reconstruction.py /path/to/palikoi /path/to/PlateMotionModel_and_GeometryFiles.zip /tmp/earth-zahirovic-2022 /tmp/plate-validation.json
```

The verifier writes `palikoi-plate-validation/1` with the tested executable's digest in `palikoi_binary_sha256`. Archived reports use `mantlume-plate-validation/1` and `mantlume_binary_sha256`.

The verification queries PyGPlates directly over source knots, near handoffs and at fractional ages. It matched **42,340 reconstructed coordinates**, including **40,880 non-anchor plate chains**, and agreed on **1,460 requests without a connected path**. The largest coordinate difference in the macOS ARM64 run was **0.000155 m** on a 6,371,008.8 m reference sphere. This comparison quantifies numerical agreement for the pinned model.

All **411** slices matched the resolved plate, network and shared-segment counts. Seven slices at 0, 10, 70, 120, 207, 300 and 410 Ma also matched their topology coordinates and adjacency. The stored vertices are rounded to 7 decimal places in geographic degrees. The worst differences across the full set were about `5.37e-7 sr` for summed polygon area and `3.23e-6 rad` for summed segment arc length. Area totals include overlapping plates and deformation networks. Arc totals measure the complete list of shared subsegments.

| Age (Ma) | Resolved plates | Deformation networks | Boundary segments |
| ---: | ---: | ---: | ---: |
| 0 | 50 | 68 | 1,207 |
| 70 | 33 | 38 | 864 |
| 120 | 34 | 29 | 642 |
| 410 | 18 | 0 | 81 |

## Local MCP

Register the extracted pack in `PALIKOI_ATLAS_PACKS`. Call `reconstruct_plate_points` with `pack_id`, `version` and the request's `points` array. Call `read_plate_topology` with the same pack identity and a whole-number `age_ma`. Set `include_geometry` to `true` to return the resolved coordinates and adjacency along with the summary. Both tools return the manifest hash to identify the exact input.

## Stage kinematics

Each kinematics point supplies latitude, east longitude, plate ID, `older_ma`, `younger_ma` and whole-Ma `topology_age_ma`. The stage pole rotates the older location toward the younger one. The midpoint velocity uses centered position differences with a documented interval. Distances include arc interiors and endpoints of pinned trench and ridge segments. MCP exposes the same operation as `read_plate_kinematics`.

For a coupled cooling-age study, set `plate_context` with `pack_id`, `version`, `manifest_sha256`, `plate_id`, and a `plate_assignment_source`. Each entry in `intervals` specifies `older_frame`, `younger_frame` and a whole-Ma `topology_age_ma` between those two frames. The point comes from the saved assay location and the interval ages come from its recalculated trajectory. EarthByte 3.0 covers 0–410 Ma. The Grenvillian Whetstone Lake transect predates that model's topology window. [Cooling-age Study workflow](Thermochronology.md)
