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

static int write_sparse_records(char *path)
{
    a_iostream_t *output = init_a_HDDM(path);
    if (!output)
        return EXIT_FAILURE;

    for (int id = 0; id < 3; ++id) {
        a_HDDM_t *record = make_a_HDDM();
        a_PhysicsEvent_t *event = record->physicsEvent = make_a_PhysicsEvent();
        event->eventNo = id;
        event->runNo = RUN_NUMBER;
        if (id > 0)
            event->forwardTOF = make_a_ForwardTOF();
        if (id == 1)
            event->forwardTOF->slabs = make_a_Slabs(1);
        if (id == 2) {
            a_Slabs_t *slabs = event->forwardTOF->slabs = make_a_Slabs(1);
            slabs->mult = 1;
            slabs->in[0].y = 1.25f;
        }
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

static int copy_records(char *source, char *destination)
{
    a_iostream_t *input = open_a_HDDM(source);
    if (!input)
        return EXIT_FAILURE;
    a_iostream_t *output = init_a_HDDM(destination);
    if (!output) {
        close_a_HDDM(input);
        return EXIT_FAILURE;
    }

    size_t count = 0;
    int status = EXIT_SUCCESS;
    a_HDDM_t *record;
    while ((record = read_a_HDDM(input)) != NULL) {
        // The generated C writer releases the decoded record.
        if (flush_a_HDDM(record, output) < 0) {
            status = EXIT_FAILURE;
            break;
        }
        ++count;
    }
    if (!feof(input->fd) || ferror(input->fd) || fflush(output->fd) == EOF)
        status = EXIT_FAILURE;

    close_a_HDDM(output);
    close_a_HDDM(input);
    if (status == EXIT_SUCCESS)
        printf("%zu\n", count);
    return status;
}

int main(int argc, char **argv)
{
    if (argc == 3 && strcmp(argv[1], "read") == 0)
        return report_peak_rss(read_records(argv[2]));
    if (argc == 3 && strcmp(argv[1], "write-empty") == 0)
        return write_records(argv[2], 0);
    if (argc == 3 && strcmp(argv[1], "write-sparse") == 0)
        return write_sparse_records(argv[2]);
    if (argc == 4 && strcmp(argv[1], "copy") == 0)
        return copy_records(argv[2], argv[3]);
    if (argc == 4 && strcmp(argv[1], "write") == 0) {
        int count = parse_record_count(argv[3]);
        if (count > 0)
            return report_peak_rss(write_records(argv[2], count));
    }
    fprintf(stderr, "Usage: %s read FILE | write FILE RECORDS | write-empty FILE | "
                    "write-sparse FILE | copy INPUT OUTPUT\n",
            argv[0]);
    return EXIT_FAILURE;
}
