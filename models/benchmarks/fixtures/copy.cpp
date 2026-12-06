#include <iostream>

#include "../copy_records.hpp"
#include HDDM_HEADER

namespace model = HDDM_NAMESPACE;

int main(int argc, char **argv)
{
    if (argc != 3) {
        std::cerr << "Usage: " << argv[0] << " INPUT OUTPUT\n";
        return 1;
    }
    try {
        return copy_records<model::istream, model::ostream, model::HDDM>(argv[1], argv[2]);
    } catch (const std::exception &error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
