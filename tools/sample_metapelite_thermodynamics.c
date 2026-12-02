/* Reference-only sampler. Mantlume ships numeric coefficients in place of this program. */
#include <math.h>
#include <stdio.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include "MAGEMin_api.h"
#include "TC_database/tc_gss_function.h"
#include "TC_database/objective_functions.h"
#include "TC_database/SS_xeos_PC_mp.h"

static void series(const double *values, int count) {
    for (int i = 0; i < count; ++i) printf(" %.15g", values[i]);
}

static int supported(const char *name) {
    const char *ignored[] = {"mt", "ilmm", "DEW"};
    for (unsigned i = 0; i < sizeof ignored / sizeof *ignored; ++i) {
        if (!strcmp(name, ignored[i])) return 0;
    }
    return 1;
}

static void evaluations(MAGEMin_Handle *h) {
    double p, t;
    while (scanf("%lf %lf", &p, &t) == 2) {
        bulk_info bulk = h->z_b;
        bulk.P = p;
        bulk.T = t + 273.15;
        h->gv = ComputeG0_point(h->gv.EM_database, bulk, h->gv, h->DB.PP_ref_db, h->DB.SS_ref_db);
        for (int i = 0; i < h->gv.len_pp; ++i) {
            char *name = h->gv.PP_list[i];
            const char *physical = " H2O q crst trd coe ky and sill ru sph cor zo stv ";
            char token[30];
            snprintf(token, sizeof token, " %s ", name);
            if (!strstr(physical, token)) continue;
            PP_ref a = h->DB.PP_ref_db[i];
            printf("pure %s", name);
            series(a.Comp, h->gv.len_ox);
            printf(" %.15g\n", a.gbase);
        }
        for (int s = 0; s < h->gv.len_ss; ++s) {
            char *name = h->gv.SS_list[s];
            if (!supported(name)) continue;
            SS_ref ph = h->DB.SS_ref_db[s];
            printf("phase %s %d %d %d", name, ph.n_em, ph.n_sf, ph.n_v);
            for (int e = 0; e < ph.n_em; ++e) printf(" %s", ph.EM_list[e]);
            for (int e = 0; e < ph.n_em; ++e) series(ph.Comp[e], h->gv.len_ox);
            series(ph.gbase, ph.n_em);
            series(ph.W, ph.n_w);
            if (ph.n_v != 0) series(ph.v, ph.n_em);
            printf("\n");
        }
        puts("end");
    }
}

static void activities(MAGEMin_Handle *h) {
    PC_type functions[h->gv.len_ss];
    PC_ref samples[h->gv.len_ss];
    TC_mp_PC_init(functions, h->gv);
    uint32_t sequence = 512;
    for (int s = 0; s < h->gv.len_ss; ++s) {
        char *name = h->gv.SS_list[s];
        if (!supported(name)) continue;
        SS_ref *phase = &h->DB.SS_ref_db[s];
        for (int e = 0; e < phase->n_em; ++e) phase->gb_lvl[e] = phase->gbase[e];
        SS_mp_pc_init_function(samples, s, name, h->gv);
        const struct ss_pc *points = samples[s].ss_pc_xeos;
        int count = h->gv.n_SS_PC[s];
        printf("sample %s %d %d %d\n", name, phase->n_em, phase->n_sf, count);
        printf("bounds");
        for (int j = 0; j < phase->n_xeos; ++j) series(phase->bounds_ref[j], 2);
        printf("\n");
        for (int i = 0; i < count; ++i) {
            for (int j = 0; j < 7; ++j) {
                double coord[phase->n_xeos];
                for (int k = 0; k < phase->n_xeos; ++k) {
                    double jitter = 0.0;
                    if (j != 0) {
                        sequence ^= sequence << 13;
                        sequence ^= sequence >> 17;
                        sequence ^= sequence << 5;
                        jitter = 0.04 * (sequence * (2.0 / UINT32_MAX) - 1.0);
                    }
                    coord[k] = points[i].xeos_pc[k] + jitter;
                    if (j != 0) coord[k] = fmax(phase->bounds_ref[k][0], fmin(phase->bounds_ref[k][1], coord[k]));
                }
                double g = functions[s](phase->n_xeos, coord, NULL, phase);
                if (!isfinite(g)) continue;
                int ok = 1;
                for (int k = 0; k < phase->n_sf; ++k) {
                    if (phase->sf[k] <= 1e-10 || phase->sf[k] > 1.0 + 1e-10) ok = 0;
                }
                if (!ok) continue;
                printf("row");
                series(coord, phase->n_xeos);
                series(phase->p, phase->n_em);
                series(phase->sf, phase->n_sf);
                for (int e = 0; e < phase->n_em; ++e) {
                    const double log_a = (phase->mu[e] - phase->gbase[e] - phase->mu_Gex[e]) / (phase->R * phase->T);
                    printf(" %.15g", log_a);
                }
                printf(" %.15g\n", phase->df_raw);
            }
        }
    }
}

int main(int argc, char **argv) {
    MAGEMin_Handle *handle = MAGEMin_Init("mp", -1);
    if (!handle) return EXIT_FAILURE;
    const double bulk[] = {60, 22, 1, 2, 5, 4, 2, 1, 0.12, 0.1, 3};
    const stb_system *result = MAGEMin_ComputeEquilibrium(handle, 6.0, 695.0, bulk, "wt");
    if (!result || strncmp(result->MAGEMin_ver, "2.1.0", 5) || handle->gv.EM_dataset != 62) {
        fputs("Expected MAGEMin 2.1.0 with tc_ds62.\n", stderr);
        MAGEMin_Free(handle);
        return EXIT_FAILURE;
    }
    if (argc == 2 && !strcmp(argv[1], "activities")) activities(handle);
    else evaluations(handle);
    MAGEMin_Free(handle);
    return EXIT_SUCCESS;
}
