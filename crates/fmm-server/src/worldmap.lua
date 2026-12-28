-- Mod jetable chargé avec une copie de la save (voir worldmap.rs) : écrit les couleurs de carte de
-- chaque surface dans script-output, puis s'arrête. La vraie partie ne le voit jamais.
--   P r g b a          couleur suivante de la palette (numérotée depuis 0)
--   S {json}           nouvelle surface
--   C x y suites       zone de 32 × 32 cases ; suite = 2 caractères de couleur, 1 de longueur
--   N / E c,x,y,l,h;   éléments neutres (arbres, minerais), puis bâtiments des équipes
local FILE = "fmm-map.txt"
local MAX_CHUNKS = 60000
local tools
local tile_protos

local function code(n) return string.char(35 + math.floor(n / 90), 35 + n % 90) end

script.on_init(function()
  tools = helpers or game
  tile_protos = prototypes and prototypes.tile or game.tile_prototypes
  local out, colors, count = {}, {}, 0
  local function flush() tools.write_file(FILE, table.concat(out), true); out = {} end
  local function color(c)
    local r, g, b, a = c.r or 0, c.g or 0, c.b or 0, c.a or 1
    if r <= 1 and g <= 1 and b <= 1 and a <= 1 then r, g, b, a = r * 255, g * 255, b * 255, a * 255 end
    local line = string.format("P %d %d %d %d\n", r, g, b, a)
    local n = colors[line]
    if not n then
      if count >= 8000 then return 0 end
      n = count; count = count + 1; colors[line] = n; out[#out + 1] = line
    end
    return n
  end
  local tiles = setmetatable({}, { __index = function(t, name)
    local v = code(color(tile_protos[name].map_color)); t[name] = v; return v
  end })
  -- Couleur d'une entité : { neutre, à nous, ennemie } ; faux si elle ne se voit pas sur la carte.
  local MOBILE = { character = 1, fish = 1, unit = 1, ["spider-unit"] = 1, ["construction-robot"] = 1, ["logistic-robot"] = 1, ["combat-robot"] = 1, corpse = 1, ["character-corpse"] = 1 }
  local protos = setmetatable({}, { __index = function(t, name)
    local e = t.entity
    local p, v = e.prototype, false
    if not MOBILE[p.type] and not p.has_flag("not-on-map") then
      v = { p.map_color and color(p.map_color), p.friendly_map_color and color(p.friendly_map_color), p.enemy_map_color and color(p.enemy_map_color) }
    end
    t[name] = v
    return v
  end })

  local teams = {}
  for _, p in pairs(game.players) do teams[p.force.name] = p.force end
  if not next(teams) then teams.player = game.forces.player end

  -- Sans joueur, le jeu n'enregistre aucune exploration : on montre alors le terrain de départ.
  local nobody = #game.players == 0

  local todo, total = {}, 0
  for _, s in pairs(game.surfaces) do
    local platform, planet = helpers and s.platform, helpers and s.planet
    local hidden = not planet and not platform and s.name ~= "nauvis"
    for _, f in pairs(teams) do
      local ok, h = pcall(function() return f.get_surface_hidden(s) end)
      if not (ok and h) then hidden = false end
    end
    local chunks = {}
    if not hidden then
      for c in s.get_chunks() do
        local seen = nobody or platform and true or false
        for _, f in pairs(teams) do seen = seen or f.is_chunk_charted(s, c) end
        if seen and s.is_chunk_generated(c) then chunks[#chunks + 1] = { c.x, c.y } end
      end
    end
    local full = #chunks
    if full > MAX_CHUNKS then
      table.sort(chunks, function(a, b) return a[1] * a[1] + a[2] * a[2] < b[1] * b[1] + b[2] * b[2] end)
      for i = full, MAX_CHUNKS + 1, -1 do chunks[i] = nil end
    end
    if full > 0 then
      total = total + #chunks
      todo[#todo + 1] = { s = s, chunks = chunks, info = {
        id = s.index, name = platform and platform.name or s.name, truncated = full > MAX_CHUNKS, unexplored = nobody,
        kind = platform and "platform" or (planet or s.name == "nauvis") and "planet" or "other" } }
    end
  end

  local done, floor, char, concat = 0, math.floor, string.char, table.concat
  for _, w in ipairs(todo) do
    local s, platform = w.s, w.info.kind == "platform"
    out[#out + 1] = "S " .. tools.table_to_json(w.info) .. "\n"
    for _, c in ipairs(w.chunks) do
      local x0, y0 = c[1] * 32, c[2] * 32
      -- Le vide autour d'un vaisseau, de loin le plus fréquent : écarté sans lire chaque case.
      if platform and s.count_tiles_filtered { name = "empty-space", area = { { x0, y0 }, { x0 + 32, y0 + 32 } } } == 1024 then goto void end
      do
      local runs, n, last, len, void = {}, 0, nil, 0, true
      for y = y0, y0 + 31 do
        for x = x0, x0 + 31 do
          local name = s.get_tile(x, y).name
          if void and name ~= "empty-space" then void = false end
          if name == last and len < 90 then
            len = len + 1
          else
            if last then n = n + 1; runs[n] = tiles[last] .. char(34 + len) end
            last, len = name, 1
          end
        end
      end
      runs[n + 1] = tiles[last] .. char(34 + len)
      if not (platform and void) then
        local neutral, built = {}, {}
        for _, e in pairs(s.find_entities_filtered { area = { { x0, y0 }, { x0 + 32, y0 + 32 } } }) do
          local pos = e.position
          if floor(pos.x / 32) == c[1] and floor(pos.y / 32) == c[2] then
            protos.entity = e
            local v = protos[e.name]
            if v then
              local f = e.force
              local wild = f.name == "neutral"
              local k = wild and v[1]
              if not wild then
                k = v[3]
                for _, t in pairs(teams) do if t == f or t.get_friend(f) then k = v[2] end end
              end
              if k then
                local b = e.bounding_box
                local x, y = floor(b.left_top.x + 0.1), floor(b.left_top.y + 0.1)
                local l, h = math.ceil(b.right_bottom.x - 0.1) - x, math.ceil(b.right_bottom.y - 0.1) - y
                local list = wild and neutral or built
                list[#list + 1] = k .. "," .. x .. "," .. y .. "," .. (l < 1 and 1 or l) .. "," .. (h < 1 and 1 or h) .. ";"
              end
            end
          end
        end
        out[#out + 1] = "C " .. c[1] .. " " .. c[2] .. " " .. concat(runs) .. "\n"
        if neutral[1] then out[#out + 1] = "N " .. concat(neutral) .. "\n" end
        if built[1] then out[#out + 1] = "E " .. concat(built) .. "\n" end
      end
      end
      ::void::
      done = done + 1
      if done % 200 == 0 then flush(); log("fmm-map " .. floor(done * 100 / total)) end
    end
  end
  flush()
  log("fmm-map fini")
  error("fmm-map : lecture terminée")
end)
