/* Reference-only sampler. Palikoi ships numeric coefficients in place of this program. */
#include <math.h>
#include <stdio.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#ifdef PALIKOI_MAGEMIN_HOLLAND_2018
#include "MAGEMin.h"
#include "dump_function.h"
#include "objective_functions.h"
#include "pp_min_function.h"
#include "ss_min_function.h"
#include "toolkit.h"

/* API signatures in the v1.3.4 reference library. Its initialize.h defines
   functions and global data, so the sampler only declares the functions used. */
extern global_variable reset_gv(global_variable, bulk_info, PP_ref *, SS_ref *);
extern bulk_info reset_z_b_bulk(global_variable, bulk_info);
extern void init_simplex_A(simplex_data *, global_variable);
extern void init_simplex_B_em(simplex_data *, global_variable);
extern void reset_simplex_A(simplex_data *, bulk_info, global_variable);
extern void reset_simplex_B_em(simplex_data *, global_variable);
extern void reset_cp(global_variable, bulk_info, csd_phase_set *);
extern void reset_SS(global_variable, bulk_info, SS_ref *);
extern void reset_sp(global_variable, stb_system *);
extern void SS_ig_pc_init_function(PC_ref *, int, char *);

typedef struct {
    global_variable gv;
    bulk_info z_b;
    Databases DB;
    simplex_data simplex;
} MAGEMin_Handle;

static void reference_bulk(MAGEMin_Handle *h, double p, double t, const double *weights) {
    for (int i = 0; i < h->gv.len_ox; ++i) {
        h->gv.bulk_rock[i] = weights[i] / h->z_b.masspo[i];
    }
    norm_array(h->gv.bulk_rock, h->gv.len_ox);
    h->z_b.P = p;
    h->z_b.T = t + 273.15;
    h->gv = reset_gv(h->gv, h->z_b, h->DB.PP_ref_db, h->DB.SS_ref_db);
    h->z_b = reset_z_b_bulk(h->gv, h->z_b);
    reset_simplex_A(&h->simplex, h->z_b, h->gv);
    reset_simplex_B_em(&h->simplex, h->gv);
    reset_cp(h->gv, h->z_b, h->DB.cp);
    reset_SS(h->gv, h->z_b, h->DB.SS_ref_db);
    reset_sp(h->gv, h->DB.sp);
}

static void standard_state(MAGEMin_Handle *h, bulk_info bulk) {
    h->gv = init_em_db(h->gv.EM_database, bulk, h->gv, h->DB.PP_ref_db);
    h->gv = init_ss_db(h->gv.EM_database, bulk, h->gv, h->DB.SS_ref_db);
}

static const double igneous_reference_bulk[] = {49, 16, 10, 6, 11, 0.7, 3, 1.5, 0.25, 0.05, 2};
static const char *physical = " q crst trd coe stv ky sill and ru sph wo pswo ne O2 ";
#else
#include "MAGEMin_api.h"
#include "TC_database/tc_gss_function.h"
#include "TC_database/objective_functions.h"
#include "TC_database/SS_xeos_PC_mp.h"
#include "TC_database/SS_xeos_PC_mb.h"

static int metabasite;

static void standard_state(MAGEMin_Handle *h, bulk_info bulk) {
    h->gv = ComputeG0_point(h->gv.EM_database, bulk, h->gv, h->DB.PP_ref_db, h->DB.SS_ref_db);
}
#endif

static void series(const double *values, int count) {
    for (int i = 0; i < count; ++i) printf(" %.15g", values[i]);
}

static int supported(const char *name) {
#ifdef PALIKOI_MAGEMIN_HOLLAND_2018
    return 1;
#else
    if (metabasite) return strcmp(name, "dio") && strcmp(name, "ilmm");
    const char *ignored[] = {"mt", "ilmm", "DEW"};
    for (unsigned i = 0; i < sizeof ignored / sizeof *ignored; ++i) {
        if (!strcmp(name, ignored[i])) return 0;
    }
    return 1;
#endif
}

static void evaluations(MAGEMin_Handle *h) {
    double p, t;
    while (scanf("%lf %lf", &p, &t) == 2) {
        bulk_info bulk = h->z_b;
        bulk.P = p;
        bulk.T = t + 273.15;
        standard_state(h, bulk);
        for (int i = 0; i < h->gv.len_pp; ++i) {
            char *name = h->gv.PP_list[i];
#ifndef PALIKOI_MAGEMIN_HOLLAND_2018
            const char *physical = metabasite
                ? " H2O q crst trd coe law ky and sill ru sph cor zo ab O2 "
                : " H2O q crst trd coe ky and sill ru sph cor zo stv ";
#endif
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
#ifdef PALIKOI_MAGEMIN_HOLLAND_2018
    obj_type functions[h->gv.len_ss];
    SS_ig_objective_init_function(functions, h->gv);
#else
    PC_type functions[h->gv.len_ss];
    if (metabasite) TC_mb_PC_init(functions, h->gv);
    else TC_mp_PC_init(functions, h->gv);
#endif
    PC_ref samples[h->gv.len_ss];
    uint32_t sequence = 512;
    for (int s = 0; s < h->gv.len_ss; ++s) {
        char *name = h->gv.SS_list[s];
        if (!supported(name)) continue;
        SS_ref *phase = &h->DB.SS_ref_db[s];
        for (int e = 0; e < phase->n_em; ++e) phase->gb_lvl[e] = phase->gbase[e];
#ifdef PALIKOI_MAGEMIN_HOLLAND_2018
        SS_ig_pc_init_function(samples, s, name);
#else
        if (metabasite) SS_mb_pc_init_function(samples, s, name, h->gv);
        else SS_mp_pc_init_function(samples, s, name, h->gv);
#endif
        const struct ss_pc *points = samples[s].ss_pc_xeos;
        int count = h->gv.n_SS_PC[s];
        const int reference_count = count;
#ifdef PALIKOI_MAGEMIN_HOLLAND_2018
        /* The legacy fluid library exposes only a pure-water seed. Probe the
           interior independently to recover its full activity law. */
        int fluid = !strcmp(name, "fl");
        if (fluid) count = 1024;
#endif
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
                    coord[k] = points[i % reference_count].xeos_pc[k] + jitter;
                    if (j != 0) coord[k] = fmax(phase->bounds_ref[k][0], fmin(phase->bounds_ref[k][1], coord[k]));
                }
#ifdef PALIKOI_MAGEMIN_HOLLAND_2018
                if (fluid) {
                    double sum = 0.0;
                    for (int k = 0; k < phase->n_xeos; ++k) {
                        sequence ^= sequence << 13;
                        sequence ^= sequence >> 17;
                        sequence ^= sequence << 5;
                        coord[k] = -log((1.0 + sequence) / (2.0 + UINT32_MAX));
                        sum += coord[k];
                    }
                    const double load = (0.01 + 0.97 * (i + 0.5) / count) / sum;
                    for (int k = 0; k < phase->n_xeos; ++k) coord[k] *= load;
                } else if (j == 0) {
                    int inside_bounds = 1;
                    for (int k = 0; k < phase->n_xeos; ++k) {
                        if (coord[k] < phase->bounds_ref[k][0] || coord[k] > phase->bounds_ref[k][1]) {
                            inside_bounds = 0;
                        }
                    }
                    if (!inside_bounds) continue;
                }
#endif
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

#ifdef PALIKOI_MAGEMIN_HOLLAND_2018
static int equilibria(MAGEMin_Handle *h) {
    double p, t, weights[11];
    while (scanf("%lf %lf", &p, &t) == 2) {
        for (int i = 0; i < 11; ++i) {
            if (scanf("%lf", &weights[i]) != 1 || !isfinite(weights[i])) return EXIT_FAILURE;
        }
        reference_bulk(h, p, t, weights);
        const io_data input = {0};
        h->gv = ComputeEquilibrium_Point(h->gv.EM_database, input, h->z_b, h->gv,
            &h->simplex, h->DB.PP_ref_db, h->DB.SS_ref_db, h->DB.cp);
        if (h->gv.status < 0 || h->gv.status > 2) return EXIT_FAILURE;
        h->gv = ComputePostProcessing(h->gv.EM_database, h->z_b, h->gv,
            h->DB.PP_ref_db, h->DB.SS_ref_db, h->DB.cp);
        fill_output_struct(h->gv, h->z_b,
            h->DB.PP_ref_db, h->DB.SS_ref_db, h->DB.cp, h->DB.sp);
        stb_system *result = h->DB.sp;
        printf("state %.12g %.12g", p, t);
        series(result->bulk_wt, h->gv.len_ox);
        puts("");
        for (int i = 0; i < result->n_SS + result->n_PP; ++i) {
            const int id = result->ph_id[i];
            const int solution = result->ph_type[i] == 1;
            const double *composition = solution ? result->SS[id].Comp_wt : result->PP[id].Comp_wt;
            printf("phase %s %.15g", result->ph[i], result->ph_frac_wt[i]);
            series(composition, h->gv.len_ox);
            puts("");
        }
        puts("end");
    }
    return EXIT_SUCCESS;
}

int main(int argc, char **argv) {
    MAGEMin_Handle handle = {0};
    handle.gv = global_variable_alloc(&handle.z_b);
    handle.gv.EM_database = 2;
    handle.gv.verbose = -1;
    handle.gv = global_variable_init(handle.gv, &handle.z_b);
    if (strncmp(handle.gv.version, "1.3.3 ", 6) || handle.gv.len_ox != 11) {
        fputs("Expected MAGEMin v1.3.4 source with the Holland igneous model and tc_ds634.\n", stderr);
        return EXIT_FAILURE;
    }
    handle.DB = InitializeDatabases(handle.gv, handle.gv.EM_database);
    init_simplex_A(&handle.simplex, handle.gv);
    init_simplex_B_em(&handle.simplex, handle.gv);
    reference_bulk(&handle, 6.0, 1140.0, igneous_reference_bulk);
    standard_state(&handle, handle.z_b);
    int status = EXIT_SUCCESS;
    if (argc == 2 && !strcmp(argv[1], "activities")) activities(&handle);
    else if (argc == 2 && !strcmp(argv[1], "equilibria")) status = equilibria(&handle);
    else if (argc == 1) evaluations(&handle);
    else status = EXIT_FAILURE;
    FreeDatabases(handle.gv, handle.DB);
    return status;
}
#else
int main(int argc, char **argv) {
    int activities_only = 0;
    for (int i = 1; i < argc; ++i) {
        if (!strcmp(argv[i], "mb")) metabasite = 1;
        else if (!strcmp(argv[i], "activities")) activities_only = 1;
        else return EXIT_FAILURE;
    }
    MAGEMin_Handle *handle = MAGEMin_Init(metabasite ? "mb" : "mp", -1);
    if (!handle) return EXIT_FAILURE;
    const double bulk[] = {60, 22, 1, 2, 5, 4, 2, 1, 0.12, 0.1, 3};
    const double amphibolite[] = {49, 16, 10, 6, 11, 0.7, 3, 1.5, 0.25, 2};
    const stb_system *result = MAGEMin_ComputeEquilibrium(handle, 6.0,
        metabasite ? 795.0 : 695.0, metabasite ? amphibolite : bulk, "wt");
    if (!result || strncmp(result->MAGEMin_ver, "2.1.0", 5) || handle->gv.EM_dataset != 62) {
        fputs("Expected MAGEMin 2.1.0 with tc_ds62.\n", stderr);
        MAGEMin_Free(handle);
        return EXIT_FAILURE;
    }
    if (activities_only) activities(handle);
    else evaluations(handle);
    MAGEMin_Free(handle);
    return EXIT_SUCCESS;
}
#endif
