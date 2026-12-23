// Runs the drivers of Wireless-Device-Battery-Monitor, in its order, and hands over what they find.
// Follows PollDevicesSnapshot in its src/devices.cpp (GPL-3.0), see docs/protocols/README.md.
#include <algorithm>
#include <cstdint>

#include "../vendor/device_prefs.h"
#include "../vendor/drivers/drivers.h"

// A setting of the original program that one driver reads. This is its default.
namespace device_prefs {
bool G435ReadDuringAudio() { return false; }
}  // namespace device_prefs

namespace {

using Driver = void (*)(PollContext&);

// Left out: HeadsetControl (starts another program), Phone Link (reads the files of another
// program), the auto-detection (asks unknown devices), XInput (hub-drivers has it).
const Driver kDrivers[] = {
    PollSinowealthReceiver,
    PollGlorious,
    PollGloriousModelI2,
    PollAula,
    PollAulaMouse,
    PollAulaHeadset,
    PollEweadn,
    PollDareu,
    PollPiao,
    PollZenith,
    PollDarmoshark,
    PollDarmosharkNrf,
    PollWaizowlOgm,
    PollAtkSerial,
    PollAtkMercury,
    PollAtkKeyboard,
    PollRedragonEvision,
    PollPulsar,
    PollAtkBitmouse,
    PollChimera,
    PollHub5565Headsets,
    PollHecateG5mPro,
    PollKysona,
    PollKeychron,
    PollIChipKeyboard,
    PollCherry,
    PollNuphy,
    PollWobkey,
    PollNuphyHalo96,
    PollCrociris,
    PollXiberia,
    PollArbiter,
    PollLamzu,
    PollEndgame,
    PollEndgameWe,
    PollVaxee,
    PollWlmouse,
    PollFinalmouse,
    PollScyrox,
    PollPwnage,
    PollNinjutso,
    PollSprime,
    PollRawm,
    PollBloody,
    PollAkko,
    PollAkkoKeyboard,
    PollRongyuan,
    PollVgnTurbo,
    PollVgnClient,
    PollAulaF99Max,
    PollSonix,
    PollSonixFefc,
    PollAjazzAj200p,
    PollHecateG5,
    PollFnatic,
    PollEweadnX23,
    PollViaDongle,
    PollSemico,
    PollAjazzAk992,
    PollSonyInzone,
    PollPlayStationLink,
    PollFractal,
    PollJabra,
    PollJbl,
    PollIkf,
    PollRog,
    PollZowie,
    PollRoyalKludge,
    PollMchose,
    PollMchoseA5,
    PollRapoo,
    PollAreson,
    PollMchoseG3,
    PollMsi,
    PollMachenike,
    PollNiceboy,
    PollMchoseModern,
    PollXiaomi,
    PollMchoseHeadset,
    PollMchoseV9Pro,
    PollMchoseV9Turbo,
    PollVgn,
    PollMchoseKeyboard,
    PollMiscMice,
    PollFantech,
    PollRaigor,
    PollDexp,
    PollGamebooster,
    PollSolakaka,
    PollRazerHeadsets,
    PollRazerKrakenV3Pro,
    PollBarracudaPro,
    PollHyperX,
    PollLogitechG435,
    PollLogitechG435Acb,
    PollGraphite,
    PollLogitechG435Jieli,
    PollLogitechG735,
    PollLogitechCenturion,
    PollLogitechG321,
    PollAstro,
    PollLogitech,
    PollRazer,
    PollSteelSeriesElite,
    PollSteelSeriesOmni,
    PollSteelSeries,
    PollAudeze,
    PollEndorfy,
    PollTurtleBeach,
    PollRoccat,
    PollAkg,
    PollNzxt,
    PollPlantronics,
    PollScuf,
    PollCorsair,
    PollCoolerMaster,
    PollPlayStation,
    PollSwitchPro,
    PollSteamController,
    PollGameSir,
    PollFlydigi,
    PollGameSirCyclone,
    PollGameSirSapjoy,
    PollGameSirBle,
    Poll8BitDo,
    PollBeitong,
    PollMojhon,
    PollSonyPulse3d,
    PollAirPods,
    PollGalaxyBuds,
    PollNothingEar,
    PollSonyHeadphones,
    PollMotoBuds,
    PollMarshall,
    PollSoundcore,
    PollMoondrop,
    PollDarkrim,
    PollZhuAudio,
    PollAlienware,
    PollMaono,
    PollPressPlayIcarus,
    PollMl903Nearlink,
    PollKnownReceivers,
    PollHidBatteryClass,
    PollJblSpeaker,
    PollBluetooth,
    PollGenericHid,
    PollArmorX,
};

}  // namespace

extern "C" {

// Strings are UTF-16, end in zero and live only during the call.
struct WdbmDevice {
    const wchar_t* key;
    const wchar_t* name;
    uint16_t vid, pid;
    uint8_t kind;  // DeviceKind
    int16_t percent;  // -1: unknown
    bool charging, full, charge_known, asleep, connected, coarse;
    const wchar_t* via;
};

// `skip` has products that no driver may touch, as vendor id << 16 | product id.
void wdbm_poll(const uint32_t* skip, size_t skipped, void (*found)(void*, const WdbmDevice*),
               void* data) {
    PollContext ctx;
    ctx.colls = EnumHidInventory().colls;
    const auto skips = [&](USHORT vid, USHORT pid) {
        return std::find(skip, skip + skipped, (uint32_t)vid << 16 | pid) != skip + skipped;
    };
    for (size_t i = 0; i < skipped; i++) ctx.Claim((USHORT)(skip[i] >> 16), (USHORT)skip[i]);
    ctx.colls.erase(std::remove_if(ctx.colls.begin(), ctx.colls.end(),
                                   [&](const HidColl& c) { return skips(c.vid, c.pid); }),
                    ctx.colls.end());
    for (Driver poll : kDrivers) {
        // One failing driver must not take the others, or the agent, with it.
        try {
            poll(ctx);
        } catch (...) {
        }
    }
    for (const DeviceStatus& s : DedupeByKey(std::move(ctx.out))) {
        if (s.vid && skips(s.vid, s.pid)) continue;
        const WdbmDevice device = {
            s.key.c_str(),
            s.name.c_str(),
            s.vid,
            s.pid,
            (uint8_t)s.kind,
            (int16_t)s.percent,
            s.charging,
            s.full,
            s.chargeKnown || s.charging || s.full,
            s.asleep,
            s.connected,
            !s.levelText.empty() || s.percentFromVoltage,
            s.via.c_str(),
        };
        found(data, &device);
    }
}

void wdbm_shutdown() { ShutdownAirPods(); }

}  // extern "C"
