#include <cstring>
#include <fstream>
#include <iostream>

#include "hddm_a.hpp"
#include "workload.h"

static int write_records(const char *path, int count)
{
    std::ofstream file(path, std::ios::binary);
    file.exceptions(std::ios::failbit | std::ios::badbit);
    {
        hddm_a::ostream output(file);
        hddm_a::HDDM record;
        for (int id = 0; id < count; ++id) {
            auto &event = record.addPhysicsEvents()();
            event.setEventNo(id);
            event.setRunNo(RUN_NUMBER);
            auto slabs = event.addForwardTOFs()().addSlabs(SLABS);
            for (int slab = 0; slab < SLABS; ++slab) {
                slabs(slab).setY(slab * 0.5f);
                auto sides = slabs(slab).addSides(SIDES);
                for (int side = 0; side < SIDES; ++side) {
                    sides(side).setEnd(side);
                    auto hits = sides(side).addHits(HITS);
                    for (int hit = 0; hit < HITS; ++hit) {
                        int tick = hit_tick(id, slab, side, hit);
                        hits(hit).setDE((tick + 1) * 0.125f);
                        hits(hit).setT(tick * 0.25f);
                    }
                }
            }
            output << record;
            record.clear();
        }
    }
    file.close();
    return EXIT_SUCCESS;
}

static int read_records(const char *path)
{
    std::ifstream file(path, std::ios::binary);
    if (!file)
        return EXIT_FAILURE;
    hddm_a::istream input(file);
    hddm_a::HDDM record;
    uint64_t count = 0, checksum = 0;
    while (input >> record) {
        auto &event = record.getPhysicsEvent();
        float last_time = event.getForwardTOF().getSlab(SLABS - 1)
                              .getSide(SIDES - 1).getHit(HITS - 1).getT();
        checksum += static_cast<uint64_t>(event.getEventNo()) + event.getRunNo()
                  + static_cast<int>(last_time * 4);
        ++count;
    }
    std::cout << count << ' ' << checksum << '\n';
    return file.bad() ? EXIT_FAILURE : EXIT_SUCCESS;
}

static int copy_records(const char *source, const char *destination)
{
    std::ifstream input_file(source, std::ios::binary);
    if (!input_file)
        return EXIT_FAILURE;
    std::ofstream output_file(destination, std::ios::binary);
    output_file.exceptions(std::ios::failbit | std::ios::badbit);
    std::size_t count = 0;
    {
        hddm_a::istream input(input_file);
        hddm_a::ostream output(output_file);
        hddm_a::HDDM record;
        while (input >> record) {
            output << record;
            record.clear();
            ++count;
        }
    }
    output_file.close();
    std::cout << count << '\n';
    return input_file.bad() ? EXIT_FAILURE : EXIT_SUCCESS;
}

int main(int argc, char **argv)
{
    try {
        if (argc == 3 && std::strcmp(argv[1], "read") == 0)
            return report_peak_rss(read_records(argv[2]));
        if (argc == 4 && std::strcmp(argv[1], "copy") == 0)
            return copy_records(argv[2], argv[3]);
        if (argc == 4 && std::strcmp(argv[1], "write") == 0) {
            int count = parse_record_count(argv[3]);
            if (count > 0)
                return report_peak_rss(write_records(argv[2], count));
        }
    } catch (const std::exception &error) {
        std::cerr << error.what() << '\n';
        return EXIT_FAILURE;
    }
    std::cerr << "Usage: " << argv[0] << " read FILE | write FILE RECORDS | copy INPUT OUTPUT\n";
    return EXIT_FAILURE;
}
