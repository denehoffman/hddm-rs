#include "hddm_x.h"

#define HDDM_CLASS x
#include "worker.h"

static FixtureRecord *make_record(int index)
{
    x_HDDM_t *record = make_x_HDDM();
    x_Student_t *student = record->student = make_x_Student();
    student->name = strdup(index ? "Zoë" : "Ada Lovelace");
    x_Enrolleds_t *enrolled = student->enrolleds = make_x_Enrolleds(1);
    enrolled->mult = 1;
    enrolled->in[0].semester = 2;
    enrolled->in[0].year = 2026;

    x_Courses_t *courses = enrolled->in[0].courses = make_x_Courses(2);
    courses->mult = 2;
    courses->in[0].credits = 3;
    courses->in[0].title = strdup("Scientific computing");
    courses->in[0].result = make_x_Result();
    courses->in[0].result->Pass = 1;
    courses->in[0].result->grade = strdup("A");
    courses->in[1].credits = 4;
    courses->in[1].title = strdup("Experimental physics");
    courses->in[1].result = make_x_Result();
    courses->in[1].result->Pass = index;
    courses->in[1].result->grade = strdup(index ? "B+" : "F");
    return record;
}
