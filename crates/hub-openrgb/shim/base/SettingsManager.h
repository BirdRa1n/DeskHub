// Stands in for the SettingsManager of OpenRGB: every setting has its default value.
#pragma once

#include <string>
#include <nlohmann/json.hpp>

using json = nlohmann::json;

class SettingsManager
{
public:
    json GetSettings(std::string) { return(json::object()); }
    void SetSettings(std::string, json) {}
    void SaveSettings() {}
};
