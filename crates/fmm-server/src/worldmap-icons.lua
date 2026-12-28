-- Étape de données du mod jetable de la carte : écrit dans le journal l'icône finale de chaque
-- prototype, une fois tous les autres mods passés. Lu par icons.rs :
--   fmm-icon <tab> catégorie <tab> nom <tab> chemin|taille|échelle|dx|dy|r|g|b|a;…
local EXPECTED = { technology = 256, achievement = 128, ["item-group"] = 128, shortcut = 32 }

local function layers(p, category)
  local list = p.icons or p.icon and { { icon = p.icon, icon_size = p.icon_size } }
  if type(list) ~= "table" then return end
  local out = {}
  for _, l in ipairs(list) do
    if type(l.icon) ~= "string" then return end
    local size = l.icon_size or p.icon_size or 64
    local t, s = l.tint or {}, l.shift or {}
    local r, g, b, a = t.r or t[1], t.g or t[2], t.b or t[3], t.a or t[4]
    if not (r or g or b or a) then r, g, b = 1, 1, 1 end
    r, g, b = r or 0, g or 0, b or 0
    local div = (r > 1 or g > 1 or b > 1 or (a or 0) > 1) and 255 or 1
    out[#out + 1] = string.format("%s|%g|%g|%g|%g|%g|%g|%g|%g", l.icon, size, l.scale or (EXPECTED[category] or 64) / 2 / size,
      s.x or s[1] or 0, s.y or s[2] or 0, r / div, g / div, b / div, (a or div) / div)
  end
  return out[1] and table.concat(out, ";")
end

-- Une recette sans icône prend celle de son produit.
local function product(p)
  local name = p.main_product
  if not name or name == "" then name = p.results and p.results[1] and p.results[1].name end
  if not name then return end
  for _, category in pairs { "item", "fluid" } do
    for kind in pairs(defines.prototypes[category]) do
      local q = data.raw[kind] and data.raw[kind][name]
      if q then return layers(q, category) end
    end
  end
end

-- Images libres (« [img=nom] ») : seulement les carrées, prises au début de leur fichier.
for name, p in pairs(data.raw.sprite or {}) do
  local ok, found = pcall(function()
    local out = {}
    for _, l in ipairs(p.layers or { p }) do
      local w, h = l.width, l.height
      if type(l.size) == "table" then w, h = l.size[1], l.size[2] elseif l.size then w, h = l.size, l.size end
      if not l.filename or not w or w ~= h or (l.x or 0) ~= 0 or (l.y or 0) ~= 0 or l.position then return end
      out[#out + 1] = { icon = l.filename, icon_size = w, scale = l.scale, shift = l.shift, tint = l.tint }
    end
    return layers({ icons = out }, "sprite")
  end)
  if ok and found then log("fmm-icon\tsprite\t" .. name .. "\t" .. found) end
end

for category, kinds in pairs(defines.prototypes or {}) do
  for kind in pairs(kinds) do
    for name, p in pairs(data.raw[kind] or {}) do
      -- Un prototype bizarre ne doit pas empêcher la carte.
      local ok, found = pcall(function() return layers(p, category) or category == "recipe" and product(p) end)
      if ok and found then log("fmm-icon\t" .. category .. "\t" .. name .. "\t" .. found) end
    end
  end
end
