// Which transfers may reach the bus of the memory modules.
#pragma once

#include <cstdint>

// Every module has a chip with its size and timings at 0x50 to 0x57. Changing it can keep the
// computer from starting, and 0x30 to 0x35 lock and unlock it. The lights never need either.
// What remains are the commands that select which half of that chip is read.
inline bool transfer_allowed(uint8_t address, bool write, uint8_t command, int size, const uint8_t* data)
{
    const int QUICK = 0, BYTE = 1, BYTE_DATA = 2;
    if(!write)
    {
        return(true);
    }
    if(address >= 0x30 && address <= 0x35)
    {
        return(false);
    }
    if(address == 0x36 || address == 0x37)
    {
        return((size == BYTE || size == BYTE_DATA) && command == 0);
    }
    if(address >= 0x50 && address <= 0x57)
    {
        // The page register of DDR5.
        return(size == QUICK || (size == BYTE_DATA && command == 0x0B && data != nullptr && data[0] < 8));
    }
    return(true);
}
