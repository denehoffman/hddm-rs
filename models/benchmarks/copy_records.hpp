#pragma once

#include <fstream>
#include <iostream>

template <typename Input, typename Output, typename Record>
int copy_records(const char *source, const char *destination)
{
    std::ifstream input_file(source, std::ios::binary);
    if (!input_file)
        return 1;
    std::ofstream output_file(destination, std::ios::binary);
    output_file.exceptions(std::ios::failbit | std::ios::badbit);
    std::size_t count = 0;
    {
        Input input(input_file);
        Output output(output_file);
        Record record;
        while (input >> record) {
            output << record;
            record.clear();
            ++count;
        }
    }
    output_file.close();
    std::cout << count << '\n';
    return input_file.bad() ? 1 : 0;
}
