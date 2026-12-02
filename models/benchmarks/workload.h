#ifndef HDDM_BENCH_WORKLOAD_H
#define HDDM_BENCH_WORKLOAD_H

#include <errno.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

enum { SLABS = 4, SIDES = 2, HITS = 4, RUN_NUMBER = 90001 };

static inline int hit_tick(int event_id, int slab, int side, int hit)
{
    return event_id % 1024 + (slab * SIDES + side) * HITS + hit;
}

static inline int parse_record_count(const char *text)
{
    char *end;
    errno = 0;
    long count = strtol(text, &end, 10);
    return errno == 0 && *end == '\0' && count > 0 && count <= INT32_MAX ? (int)count : 0;
}

static inline int report_peak_rss(int status)
{
#ifdef __linux__
    if (status == EXIT_SUCCESS) {
        // VmHWM measures the current executable's address space after exec.
        FILE *proc_status = fopen("/proc/self/status", "r");
        if (proc_status) {
            char line[256];
            while (fgets(line, sizeof(line), proc_status)) {
                if (strncmp(line, "VmHWM:", 6) == 0) {
                    long kib = strtol(line + 6, NULL, 10);
                    fclose(proc_status);
                    printf("rss %ld\n", kib);
                    return EXIT_SUCCESS;
                }
            }
            fclose(proc_status);
        }
        fputs("Could not read VmHWM from /proc/self/status\n", stderr);
        return EXIT_FAILURE;
    }
#endif
    return status;
}

#endif
