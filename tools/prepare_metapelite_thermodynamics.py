"""Build thermodynamic phase coefficients from reference state evaluations."""
import argparse
import json
import subprocess
from pathlib import Path
import numpy as np
from numpy.polynomial.chebyshev import chebvander2d, chebgauss
from scipy.spatial import HalfspaceIntersection

ROWS = 11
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
REFERENCE_K = 695.0 + 273.15
R_KJ = 0.0083144


def independently_probed_rows(executable):
    blocks = {}
    for line in subprocess.check_output([executable, "activities"], text=True).splitlines():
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


def standard_states(executable, points):
    script = "".join(f"{p:.16f} {t:.16f}\n" for p, t in points)
    properties = []
    phases = {}
    for line in subprocess.check_output([executable], input=script, text=True).splitlines():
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
            formulas = [data[i:i+ROWS] for i in range(0, n*ROWS, ROWS)]
            g = data[n*ROWS:n*(ROWS+1)]
            w = data[n*(ROWS+1):n*(ROWS+1)+n*(n-1)//2]
            volumes = data[-n:] if nv else [1]*n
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
    points = HalfspaceIntersection(hs, interior[:-1]).intersections
    points = np.column_stack((points, 1 - np.sum(points, axis=1)))
    return sorted(set(map(tuple, points.round(10))))


def phase_activity(name, data, props):
    n, m = data["n"], data["m"]
    table = np.array(data["trials"])
    x = table[:,:n-1]
    p = table[:,n-1:2*n-1]
    s = table[:,2*n-1:2*n-1+m]
    loga = table[:,2*n-1+m:-1]
    sites = [ratio(p, values) for values in s.T]
    bx = np.column_stack((np.ones(len(p)), np.log(s)))
    log_laws, error = dot_coefficients(bx, loga)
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
    constraints.extend(np.array(props["formulas"]).T[i] for i in range(ROWS) if i != 8)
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
    check = p @ props["g"] + (p@v)*excess + R_KJ*REFERENCE_K * np.sum(p*(bx@log_laws),axis=1)
    # Ask for the standard state at the identical P–T evaluation used for activities.
    fit_error = max(abs(check - table[:,-1]))
    if fit_error > 1e-6:
        raise ValueError(name,"complete phase energy verification",fit_error)
    print(f"{name:4} {len(points):3} vertices, {len(constraints):2} constraints, objective error {fit_error:.2g}")
    return dict(sites=[dict(numerator=a.tolist(), denominator=b.tolist(), exponents=log_laws[i+1].tolist())
                       for i,(a,b) in enumerate(sites)],
                log_reference=log_laws[0].tolist(), vertices=points, constraints=constraints)


def thermodynamic_fit(executable):
    probe = standard_states(executable,[(6,695),(2,420),(10,720),(10,420)])[0:4]
    shape = np.array([(p,t) for p in chebgauss(ORDER[0])[0] for t in chebgauss(ORDER[1])[0]])
    fit = chebvander2d(*shape.T, [ORDER[0]-1,ORDER[1]-1]).reshape(len(shape),-1)
    inverse = np.linalg.inv(fit)
    phases = {name: {k:v for k,v in args.items() if k not in ["g","w"]} for name,args in probe[0].items()}
    p0,p1 = P[0],P[-1]
    t0,t1 = T[0],T[-1]
    for name, phase in phases.items():
        w = [np.array(props[name]["w"]) for props in probe]
        by_p = (w[3]-w[1])/(p1-p0)
        by_t = (w[2]-w[3])/(t1-t0)
        base = w[1]-p0*by_p+(-t0)*by_t
        assert np.max(abs(base+6*by_p+695*by_t-w[0]),initial=0) < 1e-8
        phase["interaction_kj"] = np.column_stack((base,by_p,by_t)).round(9).tolist()
        phase["gibbs_kj"] = []
    for lo_p,hi_p in zip(P,P[1:]):
        for lo_t,hi_t in zip(T,T[1:]):
            nodes = [(lo_p+(x+1)*(hi_p-lo_p)/2, lo_t+(y+1)*(hi_t-lo_t)/2) for x,y in shape]
            records = standard_states(executable,nodes)
            for name, phase in phases.items():
                assert all(item[name]["formulas"] == phase["formulas"] for item in records)
                coeff = (inverse @ np.array([item[name]["g"] for item in records])).T
                phase["gibbs_kj"].append(coeff.round(10).tolist())
    worst = check_fit(executable,phases)
    return probe[0], phases, worst


def check_fit(executable,phases):
    rng = np.random.default_rng(6719)
    pts = [(p,t) for p in np.linspace(P[0],P[-1],19) for t in np.linspace(T[0],T[-1],23)]
    pts += list(zip(rng.uniform(P[0],P[-1],500),rng.uniform(T[0],T[-1],500)))
    checks = standard_states(executable,pts)
    maxima = {name: 0.0 for name in phases}
    for (p,t),exact in zip(pts,checks,strict=True):
        ip = min(len(P)-2, np.searchsorted(P,p,side="right")-1)
        it = min(len(T)-2, np.searchsorted(T,t,side="right")-1)
        xy = (2*(p-P[ip])/(P[ip+1]-P[ip])-1, 2*(t-T[it])/(T[it+1]-T[it])-1)
        cheb = chebvander2d(*xy,[ORDER[0]-1,ORDER[1]-1]).flatten()
        for name,phase in phases.items():
            pred = phase["gibbs_kj"][ip*(len(T)-1)+it] @ cheb
            maxima[name] = max(maxima[name], max(abs(pred-exact[name]["g"])))
    print("Max source standard-state fits (kJ/mol):", sorted(maxima.items(),key=lambda x:-x[1])[:12])
    return max(maxima.values())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("extractor")
    parser.add_argument("output",type=Path)
    args=parser.parse_args()
    observed = independently_probed_rows(args.extractor)
    ref, phases, worst = thermodynamic_fit(args.extractor)
    if worst > 0.003:
        raise ValueError("Unverified standard-state fit", worst)
    for name, phase in phases.items():
        if name in observed:
            phase.update(phase_activity(name, observed[name], ref[name]))
        else:
            phase.update(sites=[], log_reference=[0], vertices=[[1]], constraints=[])
    args.output.write_text(json.dumps(dict(ASSETS, standard_state_check_max_kj_mol=round(worst,8), phases=phases),
                                      separators=(",",":"))+"\n")


if __name__ == "__main__":
    main()
