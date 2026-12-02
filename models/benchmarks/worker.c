#include <inttypes.h>

#include "hddm_a.h"
#include "workload.h"

static int write_records(char *path, int count)
{
    a_iostream_t *output = init_a_HDDM(path);
    if (!output)
        return EXIT_FAILURE;

    for (int id = 0; id < count; ++id) {
        a_HDDM_t *record = make_a_HDDM();
        a_PhysicsEvent_t *event = record->physicsEvent = make_a_PhysicsEvent();
        event->eventNo = id;
        event->runNo = RUN_NUMBER;
        event->forwardTOF = make_a_ForwardTOF();
        a_Slabs_t *slabs = event->forwardTOF->slabs = make_a_Slabs(SLABS);
        slabs->mult = SLABS;
        for (int slab = 0; slab < SLABS; ++slab) {
            slabs->in[slab].y = slab * 0.5f;
            a_Sides_t *sides = slabs->in[slab].sides = make_a_Sides(SIDES);
            sides->mult = SIDES;
            for (int side = 0; side < SIDES; ++side) {
                sides->in[side].end = side;
                a_Hits_t *hits = sides->in[side].hits = make_a_Hits(HITS);
                hits->mult = HITS;
                for (int hit = 0; hit < HITS; ++hit) {
                    int tick = hit_tick(id, slab, side, hit);
                    hits->in[hit].dE = (tick + 1) * 0.125f;
                    hits->in[hit].t = tick * 0.25f;
                }
            }
        }
        // The generated C writer takes ownership of the record.
        if (flush_a_HDDM(record, output) < 0) {
            close_a_HDDM(output);
            return EXIT_FAILURE;
        }
    }

    int status = fflush(output->fd);
    close_a_HDDM(output);
    return status == 0 ? EXIT_SUCCESS : EXIT_FAILURE;
}

static int read_records(char *path)
{
    a_iostream_t *input = open_a_HDDM(path);
    if (!input)
        return EXIT_FAILURE;

    uint64_t count = 0, checksum = 0;
    a_HDDM_t *record;
    while ((record = read_a_HDDM(input)) != NULL) {
        a_PhysicsEvent_t *event = record->physicsEvent;
        a_Slabs_t *slabs = event->forwardTOF->slabs;
        float last_time = slabs->in[SLABS - 1].sides->in[SIDES - 1].hits->in[HITS - 1].t;
        checksum += (uint64_t)event->eventNo + event->runNo + (int)(last_time * 4);
        ++count;

        for (unsigned slab = 0; slab < slabs->mult; ++slab) {
            a_Sides_t *sides = slabs->in[slab].sides;
            for (unsigned side = 0; side < sides->mult; ++side)
                free(sides->in[side].hits);
            free(sides);
        }
        free(slabs);
        free(event->forwardTOF);
        free(event);
        free(record);
    }
    int status = ferror(input->fd);
    close_a_HDDM(input);
    printf("%" PRIu64 " %" PRIu64 "\n", count, checksum);
    return status == 0 ? EXIT_SUCCESS : EXIT_FAILURE;
}

int main(int argc, char **argv)
{
    if (argc == 3 && strcmp(argv[1], "read") == 0)
        return report_peak_rss(read_records(argv[2]));
    if (argc == 4 && strcmp(argv[1], "write") == 0) {
        int count = parse_record_count(argv[3]);
        if (count > 0)
            return report_peak_rss(write_records(argv[2], count));
    }
    fprintf(stderr, "Usage: %s read FILE | write FILE RECORDS\n", argv[0]);
    return EXIT_FAILURE;
}
