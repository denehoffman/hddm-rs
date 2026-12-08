#include <fstream>
#include <iostream>
#include <stdexcept>
#include <string>
#include <string_view>

#include HDDM_HEADER

namespace model = HDDM_NAMESPACE;

static std::ifstream open_input(const char *path)
{
    std::ifstream file(path, std::ios::binary);
    if (!file)
        throw std::runtime_error("could not open position fixture");
    return file;
}

int main(int argc, char **argv)
{
    if (argc < 3) {
        std::cerr << "Usage: worker index INPUT | seek INPUT [START OFFSET STATUS]...\n";
        return 1;
    }
    try {
        std::string_view mode = argv[1];
        if (mode == "index" && argc == 3) {
            auto file = open_input(argv[2]);
            model::istream input(file);
            model::HDDM record;
            while (input >> record) {
                auto position = input.getPosition();
                std::cout << record.getPhysicsEvent().getEventNo() << ' '
                          << position.block_start << ' ' << position.block_offset << ' '
                          << position.block_status << '\n';
            }
        } else if (mode == "seek" && (argc - 3) % 3 == 0) {
            for (int i = 3; i < argc; i += 3) {
                // Open a fresh reader for each seek so codec state comes from the position.
                auto file = open_input(argv[2]);
                model::istream input(file);
                model::HDDM record;
                model::streamposition position(
                    std::stoull(argv[i]), std::stoul(argv[i + 1]), std::stoul(argv[i + 2]));
                input.setPosition(position);
                if (!(input >> record))
                    throw std::runtime_error("position did not identify a record");
                std::cout << record.getPhysicsEvent().getEventNo() << '\n';
            }
        } else {
            return 1;
        }
    } catch (const std::exception &error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
