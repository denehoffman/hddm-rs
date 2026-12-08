#include <fstream>
#include <iostream>
#include <string>
#include <string_view>

#include HDDM_HEADER

namespace model = HDDM_NAMESPACE;

int main(int argc, char **argv)
{
    const bool check_input = argc > 3 && std::string_view(argv[3]) == "--expect";
    const int first_change = check_input ? 4 : 3;
    if (argc < first_change || (argc - first_change) % 2 != 0) {
        std::cerr << "Usage: worker INPUT OUTPUT [--expect] [RECORD FLAGS]...\n";
        return 1;
    }
    try {
        std::ifstream input_file(argv[1], std::ios::binary);
        if (!input_file)
            return 1;
        std::ofstream output_file(argv[2], std::ios::binary);
        output_file.exceptions(std::ios::failbit | std::ios::badbit);
        std::size_t count = 0;
        int next_change = first_change;
        int flags = 0;
        {
            model::istream input(input_file);
            model::ostream output(output_file);
            model::HDDM record;
            while (input >> record) {
                if (next_change < argc && count == std::stoul(argv[next_change])) {
                    flags = std::stoi(argv[next_change + 1]);
                    if (!check_input) {
                        output.setCompression(flags & model::k_bits_compression);
                        output.setIntegrityChecks(flags & model::k_bits_integrity);
                    }
                    next_change += 2;
                }
                if (check_input && (input.getCompression() | input.getIntegrityChecks()) != flags) {
                    std::cerr << "Unexpected input stream flags at record " << count << '\n';
                    return 1;
                }
                output << record;
                record.clear();
                ++count;
            }
        }
        output_file.close();
        if (input_file.bad() || next_change != argc)
            return 1;
        std::cout << count << '\n';
        return 0;
    } catch (const std::exception &error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
