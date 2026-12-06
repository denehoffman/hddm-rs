#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define HDDM_TYPE_(class, kind) class##_##kind##_t
#define HDDM_TYPE(class, kind) HDDM_TYPE_(class, kind)
#define HDDM_CALL_(operation, class) operation##_##class##_HDDM
#define HDDM_CALL(operation, class) HDDM_CALL_(operation, class)

#ifndef HDDM_FIXTURE_RECORDS
#define HDDM_FIXTURE_RECORDS 2
#endif

typedef HDDM_TYPE(HDDM_CLASS, HDDM) FixtureRecord;
typedef HDDM_TYPE(HDDM_CLASS, iostream) FixtureStream;

static FixtureRecord *make_record(int index);

static int write_fixture(char *path)
{
    FixtureStream *output = HDDM_CALL(init, HDDM_CLASS)(path);
    if (!output)
        return EXIT_FAILURE;

    int status = EXIT_SUCCESS;
    for (int index = 0; index < HDDM_FIXTURE_RECORDS; ++index) {
        if (HDDM_CALL(flush, HDDM_CLASS)(make_record(index), output) < 0) {
            status = EXIT_FAILURE;
            break;
        }
    }
    if (fflush(output->fd) == EOF)
        status = EXIT_FAILURE;
    HDDM_CALL(close, HDDM_CLASS)(output);
    return status;
}

static int copy_fixture(char *source, char *destination)
{
    FixtureStream *input = HDDM_CALL(open, HDDM_CLASS)(source);
    if (!input)
        return EXIT_FAILURE;
    FixtureStream *output = HDDM_CALL(init, HDDM_CLASS)(destination);
    if (!output) {
        HDDM_CALL(close, HDDM_CLASS)(input);
        return EXIT_FAILURE;
    }

    size_t count = 0;
    int status = EXIT_SUCCESS;
    FixtureRecord *record;
    while ((record = HDDM_CALL(read, HDDM_CLASS)(input)) != NULL) {
        if (HDDM_CALL(flush, HDDM_CLASS)(record, output) < 0) {
            status = EXIT_FAILURE;
            break;
        }
        ++count;
    }
    if (!feof(input->fd) || ferror(input->fd) || fflush(output->fd) == EOF)
        status = EXIT_FAILURE;

    HDDM_CALL(close, HDDM_CLASS)(output);
    HDDM_CALL(close, HDDM_CLASS)(input);
    if (status == EXIT_SUCCESS)
        printf("%zu\n", count);
    return status;
}

int main(int argc, char **argv)
{
#ifdef HDDM_FIXTURE_SETUP
    HDDM_FIXTURE_SETUP();
#endif
    if (argc == 2)
        return write_fixture(argv[1]);
    if (argc == 3)
        return copy_fixture(argv[1], argv[2]);
    fprintf(stderr, "Usage: %s OUTPUT | INPUT OUTPUT\n", argv[0]);
    return EXIT_FAILURE;
}
