-- Lua cannot list a folder. LuaFileSystem is what everybody uses for it.
local lfs = require("lfs")

local function rename(folder)
  local changed = 0
  for name in lfs.dir(folder) do
    if name ~= "." and name ~= ".." then
      local path = folder .. "/" .. name
      if lfs.attributes(path, "mode") == "directory" then
        changed = changed + rename(path)
      elseif name:sub(-3) == ".js" then
        local file = assert(io.open(path, "rb"))
        local text, n = file:read("*a"):gsub("fetchUser", "loadUser")
        file:close()
        if n > 0 then
          file = assert(io.open(path, "wb"))
          file:write(text)
          file:close()
          changed = changed + 1
        end
      end
    end
  end
  return changed
end

print(rename("tree"))
