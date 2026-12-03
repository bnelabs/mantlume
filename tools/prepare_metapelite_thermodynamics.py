"""Build thermodynamic phase coefficients from reference state evaluations."""
import argparse
import json
import subprocess
from functools import partial
from pathlib import Path
import numpy as np
from numpy.polynomial.chebyshev import chebvander2d, chebgauss
from scipy.spatial import HalfspaceIntersection

P = [2, 3.5, 6, 10]
T = [420, 510, 570, 630, 680, 720]
ORDER = (7, 9)
ASSETS = {
    "format": "mantlume-metapelite-thermo/1",
    "reference": "MAGEMin 2.1.0 mp (tc_ds62)",
    "reference_release": "https://github.com/ComputationalThermodynamics/MAGEMin/releases/tag/v2.1.0",
    "reference_revision": "129845602aa559731b6b0146e4581bd0e75a2642",
    "endmembers": "https://doi.org/10.1111/j.1525-1314.2010.00923.x",
    "solutions": ["https://doi.org/10.1111/jmg.12071", "https://doi.org/10.1111/jmg.12095", "https://doi.org/10.1111/jmg.12639"],
    "pressure_breaks_kbar": P,
    "temperature_breaks_c": T,
    "chebyshev_order": ORDER,
}
R_KJ = 0.0083144
MB_REFERENCE_ASSETS = {
    "format": "palikoi-gibbs-calibration/1",
    "system": "mb",
    "oxide_order": ["SiO2", "Al2O3", "CaO", "MgO", "FeO", "K2O", "Na2O", "TiO2", "O", "H2O"],
    "reference": "MAGEMin 2.1.0 mb (tc_ds62, augite and standard ilmenite)",
    "reference_release": ASSETS["reference_release"],
    "reference_revision": ASSETS["reference_revision"],
    "endmembers": ASSETS["endmembers"],
    "solutions": ["https://doi.org/10.1111/jmg.12211"],
    "pressure_breaks_kbar": [2, 6, 10, 13, 16],
    "temperature_breaks_c": [620, 700, 780, 860, 940, 1020],
    "chebyshev_order": ORDER,
}
IG_REFERENCE_ASSETS = {
    "format": "palikoi-gibbs-calibration/1",
    "system": "ig",
    "oxide_order": ["SiO2", "Al2O3", "CaO", "MgO", "FeO", "K2O", "Na2O", "TiO2", "O", "Cr2O3", "H2O"],
    "reference": "MAGEMin v1.3.4 source (Holland et al. 2018 ig, tc_ds634)",
    "reference_release": "https://github.com/ComputationalThermodynamics/MAGEMin/tree/v1.3.4",
    "reference_revision": "e94ed19832c13ebf2795c0cd6e1bcdd80ade1434",
    "endmembers": ASSETS["endmembers"],
    "solutions": ["https://doi.org/10.1093/petrology/egy048"],
    "pressure_breaks_kbar": [0.1, 0.2, 0.4, 0.8, 1.3, 2, 4, 6, 10],
    "temperature_breaks_c": [900, 1000, 1100, 1200, 1300, 1450],
    "chebyshev_order": ORDER,
}
IG_HORNBLENDE_CORRECTION = {
    "phase": "hb",
    "endmember": "tts",
    "change": "Move the squared OH activity factor to the complementary O site of Ti-tschermakite.",
    "reference_release": "https://github.com/ComputationalThermodynamics/MAGEMin/tree/v1.4.9",
    "reference_revision": "ca78d9cd1320c7de4771db0b0fbe91e398cfa2c5",
}
SYSTEMS = {
    "mp": (ASSETS, 11, 695, []),
    "mb": (MB_REFERENCE_ASSETS, 10, 795, ["mb"]),
    "ig": (IG_REFERENCE_ASSETS, 11, 1140, []),
}


def independently_probed_rows(command):
    blocks = {}
    for line in subprocess.check_output([*command, "activities"], text=True).splitlines():
        word, *data = line.split()
        if word == "sample":
            name, ne, ns, _ = data
            model = blocks[name] = dict(n=int(ne), m=int(ns), trials=[])
        elif word == "bounds":
            model["bounds"] = np.array(data, dtype=float).reshape(-1, 2).round(4)
        elif word == "row":
            model["trials"].append([float(v) for v in data])
        else:
            raise ValueError(line)
    return blocks


def standard_states(command, rows, points):
    script = "".join(f"{p:.16f} {t:.16f}\n" for p, t in points)
    properties = []
    phases = {}
    for line in subprocess.check_output(command, input=script, text=True).splitlines():
        word, name, *data = line.split() if line != "end" else ("end", "")
        if word == "end":
            properties.append(phases)
            phases = {}
        elif word == "pure":
            v = list(map(float, data))
            phases[name] = dict(formulas=[v[:-1]], g=v[-1:], codes=[name], w=[], volumes=[1])
        elif word == "phase":
            n, m, nv = map(int, data[:3])
            codes = data[3:3+n]
            f = 3+n
            data = list(map(float, data[f:]))
            formulas = [data[i:i+rows] for i in range(0, n*rows, rows)]
            g = data[n*rows:n*(rows+1)]
            w = data[n*(rows+1):n*(rows+1)+n*(n-1)//2]
            volumes = data[-n:] if nv else [1]*n
            if not any(volumes):
                # Legacy ig stores an unused zero-filled volume array for its symmetric spinel.
                volumes = [1]*n
            phases[name] = dict(formulas=formulas, g=g, codes=codes, w=w, volumes=volumes)
        else:
            raise ValueError(line)
    if len(points) != len(properties):
        raise ValueError("Reference returned an incomplete coefficient set")
    return properties


def dot_coefficients(p, y):
    b = np.linalg.lstsq(p, y, rcond=1e-10)[0].round(10)
    error = np.max(np.abs(p @ b - y))
    return b, error


def ratio(p, y):
    """Recover the affine site amount, or its ratio to an affine site-group size."""
    b, error = dot_coefficients(p, y)
    if error < 1e-8:
        return b, np.ones(len(b))
    n = p.shape[1]
    _, s, v = np.linalg.svd(np.column_stack((p, -p*y[:, None])), full_matrices=False)
    if s[-1] > 1e-8 or s[-2] < 1e-8:
        raise ValueError("Undetermined rational site coordinate", s)
    b, d = v[-1,:n], v[-1,n:]
    scale = np.copysign(max(abs(d)), np.mean(p @ d))
    b, d = (b/scale).round(10), (d/scale).round(10)
    if np.min(p @ d) <= 0 or np.max(np.abs(p@b-y*(p@d))) > 2e-8:
        raise ValueError("Unverified rational site coordinate", b, d)
    return b, d


def vertices(interior, constraints):
    """Intersect exact physical bounds on the independent endmember coordinates."""
    hs = np.array(list({tuple(row.round(9)) for row in constraints if np.ptp(row) > 1e-8}))
    # Last proportion equals one minus the sum of the others.
    reduced = -(hs[:,:-1]-hs[:, -1:])
    hs = np.column_stack((reduced, -hs[:,-1]))
    if np.max(hs[:, :-1] @ interior[:-1]+hs[:, -1]) >= -1e-9:
        raise ValueError("No strict interior for this phase")
    if len(interior) == 2:
        # Qhull's half-space implementation starts at dimension two.
        coefficient, constant = hs.T
        ends = -constant / coefficient
        points = np.array([[max(ends[coefficient < 0])], [min(ends[coefficient > 0])]])
    else:
        points = HalfspaceIntersection(hs, interior[:-1]).intersections
    points = np.column_stack((points, 1 - np.sum(points, axis=1)))
    return sorted(set(map(tuple, points.round(10))))


def phase_activity(name, data, props, rows, temperature, *, legacy_igneous=False):
    n, m = data["n"], data["m"]
    table = np.array(data["trials"])
    x = table[:,:n-1]
    p = table[:,n-1:2*n-1]
    s = table[:,2*n-1:2*n-1+m]
    loga = table[:,2*n-1+m:-1]
    sites = [ratio(p, values) for values in s.T]
    bx = np.column_stack((np.ones(len(p)), np.log(s)))
    target = loga.copy()
    # MAGEMin v1.3.4 multiplies the ig Ti-biotite log activity by x(oxy)^2.
    scaled = legacy_igneous and name == "bi"
    if scaled:
        target[:,4] = 0.0
    log_laws, error = dot_coefficients(bx, target)
    if scaled:
        log_laws[:,4], scaled_error = dot_coefficients(bx*s[:,10,None]**2, loga[:,4])
        error = max(error, scaled_error)
    if error > 1e-8:
        raise ValueError(name, "activity law residual", error)
    constraints = []
    for num, den in sites:
        constraints.extend([num, den-num])
    for i, (values, (lower, upper)) in enumerate(zip(x.T, data["bounds"], strict=True)):
        if np.max(values)-np.min(values) < 1e-7:
            continue
        try:
            num, den = ratio(p, values)
        except ValueError:
            # The occupancy rows already constrain non-affine order coordinates.
            print(name, i, "coordinate bounded by site fractions")
            continue
        constraints.extend([num-lower*den, upper*den-num])
    # O is an excess-oxygen basis component and can be signed. Real oxide masses are nonnegative.
    constraints.extend(np.array(props["formulas"]).T[i] for i in range(rows) if i != 8)
    if any(np.min(p @ row) < -1e-8 for row in constraints):
        raise ValueError(name, "reference trial outside physical bounds")
    # Remove fixed and duplicate rows. Store dimensionless vectors for bounded line searches.
    constraints = sorted({tuple((row / max(abs(row))).round(9))
                   for row in constraints if np.ptp(row) > 1e-8})
    points = vertices(np.mean(p,axis=0), np.array(constraints))
    w = props["w"]
    v = np.array(props["volumes"])
    phi = p * v / (p @ v)[:,None]
    excess = np.zeros(len(p))
    k = 0
    for i in range(n):
        for j in range(i+1,n):
            excess += w[k]*2/(v[i]+v[j])*phi[:,i]*phi[:,j]
            k += 1
    log_activity = bx@log_laws
    if scaled:
        log_activity[:,4] *= s[:,10]**2
    check = p @ props["g"] + (p@v)*excess + R_KJ*(temperature+273.15) * np.sum(p*log_activity,axis=1)
    # Ask for the standard state at the identical P–T evaluation used for activities.
    fit_error = max(abs(check - table[:,-1]))
    if not np.isfinite(fit_error) or fit_error > 1e-6:
        raise ValueError(name,"complete phase energy verification",fit_error)
    print(f"{name:4} {len(points):3} vertices, {len(constraints):2} constraints, objective error {fit_error:.2g}")
    def describe(laws):
        return dict(sites=[dict(numerator=a.tolist(), denominator=b.tolist(), exponents=laws[i+1].tolist())
                           for i,(a,b) in enumerate(sites)], log_reference=laws[0].tolist())
    result = dict(vertices=points, constraints=constraints)
    if scaled:
        # Only the Ti-biotite endmember uses the occupancy multiplier.
        weighted = np.zeros_like(log_laws)
        weighted[:,4] = log_laws[:,4]
        log_laws[:,4] = 0
        num, den = sites[10]
        result["scaled_activity"] = dict(describe(weighted), numerator=num.tolist(), denominator=den.tolist())
    return dict(result, **describe(log_laws))


def thermodynamic_fit(read, pressure, temperature, reference_temperature):
    p0,p1 = pressure[0],pressure[-1]
    t0,t1 = temperature[0],temperature[-1]
    probe = read([(6,reference_temperature),(p0,t0),(p1,t1),(p1,t0)])
    shape = np.array([(p,t) for p in chebgauss(ORDER[0])[0] for t in chebgauss(ORDER[1])[0]])
    fit = chebvander2d(*shape.T, [ORDER[0]-1,ORDER[1]-1]).reshape(len(shape),-1)
    inverse = np.linalg.inv(fit)
    phases = {name: {k:v for k,v in args.items() if k not in ["g","w"]} for name,args in probe[0].items()}
    for name, phase in phases.items():
        w = [np.array(props[name]["w"]) for props in probe]
        by_p = (w[3]-w[1])/(p1-p0)
        by_t = (w[2]-w[3])/(t1-t0)
        base = w[1]-p0*by_p+(-t0)*by_t
        assert np.max(abs(base+6*by_p+reference_temperature*by_t-w[0]),initial=0) < 1e-8
        phase["interaction_kj"] = np.column_stack((base,by_p,by_t)).round(9).tolist()
        phase["gibbs_kj"] = []
    for lo_p,hi_p in zip(pressure,pressure[1:]):
        for lo_t,hi_t in zip(temperature,temperature[1:]):
            nodes = [(lo_p+(x+1)*(hi_p-lo_p)/2, lo_t+(y+1)*(hi_t-lo_t)/2) for x,y in shape]
            records = read(nodes)
            for name, phase in phases.items():
                assert all(item[name]["formulas"] == phase["formulas"] for item in records)
                coeff = (inverse @ np.array([item[name]["g"] for item in records])).T
                phase["gibbs_kj"].append(coeff.round(10).tolist())
    worst = check_fit(read,phases,pressure,temperature)
    return probe[0], phases, worst


def check_fit(read,phases,pressure,temperature):
    rng = np.random.default_rng(6719)
    pts = [(p,t) for p in np.linspace(pressure[0],pressure[-1],19)
           for t in np.linspace(temperature[0],temperature[-1],23)]
    pts += list(zip(rng.uniform(pressure[0],pressure[-1],500),rng.uniform(temperature[0],temperature[-1],500)))
    checks = read(pts)
    maxima = {name: 0.0 for name in phases}
    for (p,t),exact in zip(pts,checks,strict=True):
        ip = min(len(pressure)-2, np.searchsorted(pressure,p,side="right")-1)
        it = min(len(temperature)-2, np.searchsorted(temperature,t,side="right")-1)
        xy = (2*(p-pressure[ip])/(pressure[ip+1]-pressure[ip])-1,
              2*(t-temperature[it])/(temperature[it+1]-temperature[it])-1)
        cheb = chebvander2d(*xy,[ORDER[0]-1,ORDER[1]-1]).flatten()
        for name,phase in phases.items():
            pred = phase["gibbs_kj"][ip*(len(temperature)-1)+it] @ cheb
            maxima[name] = max(maxima[name], max(abs(pred-exact[name]["g"])))
    print("Max source standard-state fits (kJ/mol):", sorted(maxima.items(),key=lambda x:-x[1])[:12])
    return max(maxima.values())


def correct_igneous_hornblende(phase):
    """Apply the v1.4.9 Ti-tschermakite activity law to the legacy phase basis."""
    tts = phase["codes"].index("tts")
    titanium, hydroxyl = phase["sites"][9], phase["sites"][16]
    tts_fraction = [float(i == tts) for i in range(len(phase["codes"]))]
    if (titanium["numerator"] != tts_fraction
            or hydroxyl["numerator"] != [1.0 - value for value in tts_fraction]
            or any(value != 1.0 for site in (titanium, hydroxyl) for value in site["denominator"])
            or titanium["exponents"][tts] != 2.0
            or hydroxyl["exponents"][tts] != 2.0):
        raise ValueError("Unexpected hydroxyl or titanium coordinates in the legacy hornblende model.")
    # M2 titanium and its associated O-site occupancy both use x[7] in the reference.
    titanium["exponents"][tts] = 4.0
    hydroxyl["exponents"][tts] = 0.0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("extractor")
    parser.add_argument("output",type=Path)
    parser.add_argument("--system", choices=SYSTEMS, default="mp")
    parser.add_argument("--correct-igneous-hornblende", action="store_true")
    args=parser.parse_args()
    if args.correct_igneous_hornblende and args.system != "ig":
        parser.error("The hornblende correction applies to the legacy igneous system.")
    assets, rows, point, flags = SYSTEMS[args.system]
    command = [args.extractor, *flags]
    observed = independently_probed_rows(command)
    ref, phases, worst = thermodynamic_fit(partial(standard_states, command, rows),
                                          assets["pressure_breaks_kbar"],
                                          assets["temperature_breaks_c"], point)
    if worst > 0.003:
        raise ValueError("Unverified standard-state fit", worst)
    for name, phase in phases.items():
        if name in observed:
            phase.update(phase_activity(name, observed[name], ref[name], rows, point,
                                        legacy_igneous=args.system == "ig"))
        else:
            phase.update(sites=[], log_reference=[0], vertices=[[1]], constraints=[])
        if args.system == "ig" and name in {"fl", "hb", "bi", "ep", "cd"}:
            # Legacy G_SS_ig_function excludes these phase families in a dry bulk.
            phase["requires_oxide"] = "H2O"
    if args.correct_igneous_hornblende:
        correct_igneous_hornblende(phases["hb"])
        assets = dict(assets, activity_correction=IG_HORNBLENDE_CORRECTION)
    args.output.write_text(json.dumps(dict(assets, standard_state_check_max_kj_mol=round(worst,8), phases=phases),
                                      separators=(",",":"))+"\n")


if __name__ == "__main__":
    main()
