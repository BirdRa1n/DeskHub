#include <map>
#include <set>
#include <string>
#include <hidapi.h>
#include "gate_list.h"

#undef hid_enumerate
#undef hid_open
#undef hid_open_path

extern "C"
{
    hid_device_info* hid_enumerate(unsigned short vendor, unsigned short product);
    hid_device*      hid_open(unsigned short vendor, unsigned short product, const wchar_t* serial);
    hid_device*      hid_open_path(const char* path);
}

static std::set<unsigned int> allowed;
// Every path of an allowed product that was seen.
static std::map<std::string, unsigned int> paths;
static std::mutex             access;

void gate_allow(const unsigned int* products, size_t count)
{
    std::lock_guard<std::mutex> lock(access);
    allowed = std::set<unsigned int>(products, products + count);
    paths.clear();
}

static bool is_allowed(unsigned short vendor, unsigned short product)
{
    return(allowed.count((unsigned int)vendor << 16 | product) != 0);
}

unsigned int gate_product(const std::string& path)
{
    std::lock_guard<std::mutex> lock(access);
    auto found = paths.find(path);
    return(found == paths.end() ? 0 : found->second);
}

extern "C" hid_device_info* gate_enumerate(unsigned short vendor, unsigned short product)
{
    std::lock_guard<std::mutex> lock(access);
    hid_device_info*  first = hid_enumerate(vendor, product);
    hid_device_info** link  = &first;
    while(*link != nullptr)
    {
        hid_device_info* info = *link;
        if(is_allowed(info->vendor_id, info->product_id))
        {
            paths[info->path] = (unsigned int)info->vendor_id << 16 | info->product_id;
            link = &info->next;
        }
        else
        {
            *link      = info->next;
            info->next = nullptr;
            hid_free_enumeration(info);
        }
    }
    return(first);
}

extern "C" hid_device* gate_open(unsigned short vendor, unsigned short product, const wchar_t* serial)
{
    std::lock_guard<std::mutex> lock(access);
    return(is_allowed(vendor, product) ? hid_open(vendor, product, serial) : nullptr);
}

extern "C" hid_device* gate_open_path(const char* path)
{
    std::lock_guard<std::mutex> lock(access);
    return(paths.count(path) != 0 ? hid_open_path(path) : nullptr);
}
