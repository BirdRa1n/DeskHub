// Runs the controllers of OpenRGB without the rest of it, and offers them to Rust.
//
// Parts follow DetectionManager.cpp and RGBController.cpp of OpenRGB (GPL-2.0-or-later).

#include <cstdarg>
#include <cstdio>
#include <set>
#include <windows.h>
#include <shlobj.h>
#include <timeapi.h>
#include "DetectionManager.h"
#include "LogManager.h"
#include "PawnIOLib.h"
#include "ResourceManager.h"
#include "guard.h"
#include "pci_ids.h"

/*---------------------------------------------------------*\
| Log                                                       |
\*---------------------------------------------------------*/
LogManager* LogManager::get()
{
    static LogManager instance;
    return(&instance);
}

unsigned int LogManager::GetLogLevel()
{
    static const unsigned int level = GetEnvironmentVariableA("HUB_LOG", nullptr, 0) ? LL_DEBUG : LL_WARNING;
    return(level);
}

void LogManager::LogEntry(const char*, int, unsigned int level, const char* format, ...)
{
    if(level > GetLogLevel())
    {
        return;
    }
    va_list values;
    va_start(values, format);
    vfprintf(stderr, format, values);
    va_end(values);
    fputc('\n', stderr);
}

ResourceManager* ResourceManager::get()
{
    static ResourceManager instance;
    return(&instance);
}

/*---------------------------------------------------------*\
| PawnIO, loaded only if it is installed                    |
\*---------------------------------------------------------*/
static FARPROC pawnio(const char* name)
{
    static const HMODULE library = []() -> HMODULE
    {
        PWSTR folder = nullptr;
        if(FAILED(SHGetKnownFolderPath(FOLDERID_ProgramFiles, 0, nullptr, &folder)))
        {
            return(nullptr);
        }
        // Only from there, where nobody else can write.
        std::wstring path = std::wstring(folder) + L"\\PawnIO\\PawnIOLib.dll";
        CoTaskMemFree(folder);
        return(LoadLibraryExW(path.c_str(), nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32));
    }();
    return(library ? GetProcAddress(library, name) : nullptr);
}

#define PAWNIO_CALL(function, ...)                                          \
    auto call = (decltype(&function))pawnio(#function);                     \
    return(call ? call(__VA_ARGS__) : HRESULT_FROM_WIN32(ERROR_MOD_NOT_FOUND))

extern "C" HRESULT STDAPICALLTYPE pawnio_version(PULONG version) { PAWNIO_CALL(pawnio_version, version); }
extern "C" HRESULT STDAPICALLTYPE pawnio_open(PHANDLE handle) { PAWNIO_CALL(pawnio_open, handle); }
extern "C" HRESULT STDAPICALLTYPE pawnio_load(HANDLE handle, const UCHAR* blob, SIZE_T size) { PAWNIO_CALL(pawnio_load, handle, blob, size); }
extern "C" HRESULT STDAPICALLTYPE pawnio_close(HANDLE handle) { PAWNIO_CALL(pawnio_close, handle); }
extern "C" HRESULT STDAPICALLTYPE pawnio_execute(HANDLE handle, PCSTR name, const ULONG64* in, SIZE_T in_size, PULONG64 out, SIZE_T out_size, PSIZE_T return_size)
{
    PAWNIO_CALL(pawnio_execute, handle, name, in, in_size, out, out_size, return_size);
}

/*---------------------------------------------------------*\
| RGBController                                             |
\*---------------------------------------------------------*/
unsigned int RGBController::LEDsInZone(unsigned int index)
{
    unsigned int count = zones[index].leds_count;
    bool single = zones[index].flags & ZONE_FLAG_MANUALLY_CONFIGURABLE_SIZE_EFFECTS_ONLY;
    return(single && count > 1 ? 1 : count);
}

void RGBController::SetupColors()
{
    unsigned int total = 0;
    for(unsigned int i = 0; i < zones.size(); i++)
    {
        total += LEDsInZone(i);
    }
    colors.resize(total);
    total = 0;
    for(unsigned int i = 0; i < zones.size(); i++)
    {
        unsigned int count  = LEDsInZone(i);
        zones[i].start_idx  = total;
        zones[i].colors     = count > 0 ? &colors[total] : nullptr;
        zones[i].leds       = count > 0 && !leds.empty() ? &leds[total] : nullptr;
        total              += count;
    }
}

/*---------------------------------------------------------*\
| Detection                                                 |
\*---------------------------------------------------------*/
static bool has_memory(const i2c_smbus_info& info)
{
    IF_DRAM_SMBUS(info.pci_vendor, info.pci_device)
    {
        return(true);
    }
    return(false);
}

// Stands before every bus that is not on a graphics card.
class GuardedBus : public i2c_smbus_interface
{
public:
    GuardedBus(i2c_smbus_interface* bus) : bus(bus) { info = bus->info; }

    s32 i2c_smbus_xfer(u8 address, char read_write, u8 command, int size, i2c_smbus_data* data) override
    {
        if(!transfer_allowed(address, read_write == I2C_SMBUS_WRITE, command, size, data ? &data->byte : nullptr))
        {
            LOG_ERROR("Refused to write to 0x%02X", address);
            return(-1);
        }
        return(bus->i2c_smbus_xfer(address, read_write, command, size, data));
    }

    s32 i2c_xfer(u8, char, int*, u8*) override { return(-1); }

private:
    i2c_smbus_interface* bus;
};

DetectionManager* DetectionManager::get()
{
    static DetectionManager instance;
    return(&instance);
}

void DetectionManager::RegisterI2CBus(i2c_smbus_interface* bus)
{
    bool card = strncmp(bus->info.device_name, "PawnIO", 6) != 0;
    buses.push_back(card ? bus : new GuardedBus(bus));
    buses.back()->info.bus_id = (int)buses.size() - 1;
}

void DetectionManager::Add(const DetectedControllers& found)
{
    controllers.insert(controllers.end(), found.begin(), found.end());
}

void DetectionManager::Detect()
{
    for(auto& detector : bus_detectors)
    {
        detector();
    }
    for(auto& detector : i2c_detectors)
    {
        Add(detector(buses));
    }
    for(i2c_smbus_interface* bus : buses)
    {
        if(!has_memory(bus->info))
        {
            continue;
        }
        std::vector<SPDWrapper> slots;
        SPDMemoryType           type = SPD_RESERVED;
        for(uint8_t address = 0x50; address < 0x58; address++)
        {
            SPDDetector module(bus, address, type);
            if(module.is_valid())
            {
                slots.push_back(SPDWrapper(module));
                type = module.memory_type();
            }
        }
        for(auto& detector : dram_detectors)
        {
            if(detector.type == type && is_jedec_in_slots(slots, detector.jedec))
            {
                std::vector<SPDWrapper*> matching = slots_with_jedec(slots, detector.jedec);
                Add(detector.function(bus, matching, detector.name));
            }
        }
    }
    for(auto& detector : pci_detectors)
    {
        for(i2c_smbus_interface* bus : buses)
        {
            const i2c_smbus_info& i = bus->info;
            if(i.pci_vendor == detector.ven && i.pci_device == detector.dev
            && i.pci_subsystem_vendor == detector.subven && i.pci_subsystem_device == detector.subdev)
            {
                Add(detector.function(bus, detector.address, detector.name));
            }
        }
    }
    for(auto& detector : device_detectors)
    {
        Add(detector());
    }
}

json DetectionManager::Describe()
{
    json list = json::array();
    for(RGBController* c : controllers)
    {
        json zones = json::array();
        for(unsigned int i = 0; i < c->zones.size(); i++)
        {
            zones.push_back({ { "name", c->zones[i].name }, { "leds", c->LEDsInZone(i) } });
        }
        json modes = json::array();
        for(const mode& m : c->modes)
        {
            modes.push_back(
            {
                { "name", m.name }, { "flags", m.flags },
                { "speed", { m.speed_min, m.speed_max } },
                { "brightness", { m.brightness_min, m.brightness_max } },
                { "colors", { m.colors_min, m.colors_max } },
            });
        }
        list.push_back(
        {
            { "name", c->name }, { "vendor", c->vendor }, { "version", c->version }, { "location", c->location },
            { "kind", c->type }, { "zones", zones }, { "modes", modes },
        });
    }
    json seen = json::array();
    for(i2c_smbus_interface* bus : buses)
    {
        const i2c_smbus_info& i = bus->info;
        char ids[32];
        snprintf(ids, sizeof(ids), "%04X:%04X %04X:%04X", i.pci_vendor & 0xFFFF, i.pci_device & 0xFFFF, i.pci_subsystem_vendor & 0xFFFF, i.pci_subsystem_device & 0xFFFF);
        seen.push_back({ { "name", i.device_name }, { "ids", ids } });
    }
    json all = json::object();
    all["devices"] = list;
    all["buses"]   = seen;
    return(all);
}

void DetectionManager::Apply(std::size_t index, std::size_t mode_index, const Look& look, const std::vector<RGBColor>& mode_colors, RGBColor color)
{
    RGBController* c = controllers.at(index);
    mode&          m = c->modes.at(mode_index);
    m.brightness     = look.brightness;
    m.speed          = look.speed;
    m.direction      = look.direction;
    m.color_mode     = look.color_mode;
    if(look.color_mode == MODE_COLORS_MODE_SPECIFIC)
    {
        m.colors     = mode_colors;
    }
    // Before the mode, as some controllers send the colors together with it.
    std::fill(c->colors.begin(), c->colors.end(), color);
    c->active_mode   = (int)mode_index;
    c->DeviceUpdateMode();
    if(look.color_mode == MODE_COLORS_PER_LED && !c->colors.empty())
    {
        c->DeviceUpdateLEDs();
    }
}

/*---------------------------------------------------------*\
| For Rust                                                  |
\*---------------------------------------------------------*/

// PawnIO sleeps between the steps of a transfer. Windows makes each sleep 16 ms in a program that
// does not ask for less, and there are thousands of them.
struct ShortSleeps
{
    ShortSleeps() { timeBeginPeriod(1); }
    ~ShortSleeps() { timeEndPeriod(1); }
};

// Call once. The text stays valid until the end of the program.
extern "C" const char* orgb_detect()
{
    static std::string text;
    ShortSleeps sleeps;
    try
    {
        DetectionManager::get()->Detect();
        text = DetectionManager::get()->Describe().dump(-1, ' ', false, json::error_handler_t::replace);
        return(text.c_str());
    }
    catch(const std::exception& error)
    {
        LOG_ERROR("%s", error.what());
        return(nullptr);
    }
}

extern "C" bool orgb_apply(size_t controller, size_t mode, const Look* look, const RGBColor* colors, size_t count, RGBColor color)
{
    ShortSleeps sleeps;
    try
    {
        DetectionManager::get()->Apply(controller, mode, *look, std::vector<RGBColor>(colors, colors + count), color);
        return(true);
    }
    catch(const std::exception& error)
    {
        LOG_ERROR("%s", error.what());
        return(false);
    }
}

extern "C" bool orgb_transfer_allowed(uint8_t address, bool write, uint8_t command, int size, const uint8_t* data)
{
    return(transfer_allowed(address, write, command, size, data));
}

// Whether PawnIO, which reaches the memory modules, is installed.
extern "C" bool orgb_has_pawnio()
{
    ULONG version;
    return(SUCCEEDED(pawnio_version(&version)));
}

// How many models are known. None if the linker left the detectors out.
extern "C" size_t orgb_known()
{
    DetectionManager* m = DetectionManager::get();
    return(m->i2c_detectors.size() + m->dram_detectors.size() + m->pci_detectors.size() + m->device_detectors.size());
}
