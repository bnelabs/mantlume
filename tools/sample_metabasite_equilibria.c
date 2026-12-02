/* Preparation-only adapter for MAGEMin 2.1.0. */
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "MAGEMin_api.h"

int main(void) {
    MAGEMin_Handle *handle = MAGEMin_Init("mb", -1);
    if (!handle || handle->gv.EM_dataset != 62 || handle->gv.len_ox != 10) {
        fputs("Expected the MAGEMin 2.1.0 metabasite database with tc_ds62.\n", stderr);
        return EXIT_FAILURE;
    }
    /* Select the augite and standard ilmenite variants of the Green models. */
    const char *suppress[] = {"dio", "ilmm"};
    if (MAGEMin_SetSuppressedPhases(handle, suppress, 2) != 0) return EXIT_FAILURE;
    double pressure, temperature, weights[10];
    while (scanf("%lf %lf", &pressure, &temperature) == 2) {
        for (int k = 0; k < 10; ++k) {
            if (scanf("%lf", &weights[k]) != 1 || !isfinite(weights[k])) return EXIT_FAILURE;
        }
        const stb_system *result = MAGEMin_ComputeEquilibrium(handle, pressure, temperature, weights, "wt");
        if (!result || strncmp(result->MAGEMin_ver, "2.1.0", 5) || result->status != 0) {
            fprintf(stderr, "No accepted reference equilibrium at %g kbar and %g C\n", pressure, temperature);
            return EXIT_FAILURE;
        }
        printf("state %.12g %.12g", pressure, temperature);
        for (int k = 0; k < result->nOx; ++k) printf(" %.16g", result->bulk_wt[k]);
        puts("");
        for (int i = 0; i < result->n_ph; ++i) {
            const int id = result->ph_id[i];
            const int solution = result->ph_type[i] == 1;
            const double *composition = solution ? result->SS[id].Comp_wt : result->PP[id].Comp_wt;
            const double density = solution ? result->SS[id].rho : result->PP[id].rho;
            printf("phase %s %.16g %.16g", result->ph[i], result->ph_frac_wt[i], density);
            for (int k = 0; k < result->nOx; ++k) printf(" %.16g", composition[k]);
            puts("");
        }
        puts("end");
    }
    MAGEMin_Free(handle);
    return EXIT_SUCCESS;
}
