-- Classic ABC appearance, expressed entirely as backend layout and gestures.
-- Surface numbers are local IDs: 1 input, 2 candidates, 3 mode indicator.
local pressed, revision, cells = nil, nil, {}

local function rect(x, y, width, height)
    return { x = x, y = y, width = math.max(0, width), height = math.max(0, height) }
end

local function color(value)
    local digits = value:match("^#(%x+)$") or value:match("^0[xX](%x+)$")
    assert(digits and (#digits == 3 or #digits == 4 or #digits == 6 or #digits == 8),
        "highlight_color: expected #, 0x or 0X and 3, 4, 6 or 8 hex digits")
    if #digits <= 4 then
        digits = digits:gsub(".", function(c) return c .. c end)
    end
    local alpha = #digits == 8 and tonumber(digits:sub(7, 8), 16) or 255
    return tonumber(digits:sub(1, 6), 16), alpha
end

local function measure(text, settings, factor)
    return renderer.measure_layout {
        text = text,
        font = { family = settings.font_face, point_size = settings.font_point * (factor or 1) },
    }
end

local function rgba(rgb, alpha)
    return { red = (rgb >> 16) & 0xff, green = (rgb >> 8) & 0xff,
        blue = rgb & 0xff, alpha = alpha or 255 }
end

local function fill(nodes, x, y, w, h, rgb)
    nodes[#nodes + 1] = { FillRect = { rect = rect(x, y, w, h), color = rgba(rgb), corner_radius = 0 } }
end

local function border(nodes, x, y, w, h)
    for _, edge in ipairs {
        { 0, 0xc0c0c0, 0x000000 }, { 1, 0xffffff, 0x808080 },
        { 3, 0x808080, 0xffffff },
    } do
        local i, light, dark = table.unpack(edge)
        fill(nodes, x + i, y + i, w - 2 * i - 1, 1, light)
        fill(nodes, x + i, y + i, 1, h - 2 * i - 1, light)
        fill(nodes, x + i, y + h - i - 1, w - 2 * i, 1, dark)
        fill(nodes, x + w - i - 1, y + i, 1, h - 2 * i, dark)
    end
end

local function text(nodes, bounds, value, settings, rgb, alpha, align, factor)
    local node = {
        rect = bounds, text = value,
        font = { family = settings.font_face,
            point_size = settings.font_point * (factor or 1), align = align or "leading" },
        color = rgba(rgb, alpha),
    }
    nodes[#nodes + 1] = { Text = node }
    return node
end

local function arrow(nodes, cell)
    local b, down = cell.rect, cell.down
    local offset = pressed == cell.id and 1 or 0
    local light, dark = 0xffffff, 0x404040
    if offset == 1 then light, dark = dark, light end
    fill(nodes, b.x, b.y, 13, 1, light)
    fill(nodes, b.x, b.y, 1, 13, light)
    fill(nodes, b.x, b.y + 13, 14, 1, dark)
    fill(nodes, b.x + 13, b.y, 1, 14, dark)
    local ink = cell.enabled and 0x000000 or 0x808080
    for row = 0, 3 do
        local span = down and 3 - row or row
        fill(nodes, b.x + 6 - span + offset, b.y + 5 + row + offset,
            1 + 2 * span, 1, ink)
    end
    if cell.decorative then
        fill(nodes, b.x + 3 + offset, b.y + (down and 10 or 3) + offset, 7, 1, ink)
    end
end

local function clipped_text(nodes, bounds, value, settings, rgb, alpha, align)
    local children = {}
    text(children, bounds, value, settings, rgb, alpha, align)
    nodes[#nodes + 1] = { Clip = { rect = bounds, children = children } }
end

function render(model, context)
    if revision ~= model.revision then pressed, revision = nil, model.revision end
    cells = {}
    local s = context.settings
    assert(s.font_face:match("%S"), "font_face must be nonempty")
    local highlight, highlight_alpha = color(s.highlight_color)
    local capabilities = renderer.capabilities()
    assert(capabilities.clipping, "ABC Lua requires clipping")
    local windows = renderer.surface_capabilities()
    assert(windows.max_surfaces >= 3 and windows.explicit_origin,
        "ABC Lua requires multi-surface rendering and explicit origins")
    local function surface(id, w, h, nodes, hits)
        return { id = { custom = id },
            scene = { size = { width = w, height = h }, background = rgba(0xc0c0c0),
                nodes = nodes, hit_regions = hits },
            presentation = { size = { w, h }, scale = context.environment.scale,
                input_position = context.environment.anchor, panel_position = model.panel_position,
                antialias_mode = s.antialiasing and "default" or "aliased" } }
    end
    local nodes, hits = {}, {}
    local output = { surfaces = {} }
    if model.status.disabled then return output end
    local composition = model.context
    local preedit = composition.preedit.value
    local has_preedit, count = preedit ~= "", #composition.candidates
    local mode = not has_preedit and count == 0 and composition.auxiliary.value ~= ""
        and composition.auxiliary_kind == "AsciiMode"
    if not has_preedit and count == 0 and not mode then return output end
    local em = math.ceil(s.font_point * 96 / 72)
    local y, width = 0, 0
    local input
    if has_preedit then
        local nodes = {}
        local metrics = measure(preedit, s)
        local w = math.min(context.max_width, math.max(40, metrics.width + 14))
        local h = math.max(26, em + 10, math.ceil(metrics.height) + 8)
        border(nodes, 0, 0, w, h)
        -- Model cursor offsets are UTF-8 bytes. Invalid boundaries use the end.
        local cursor = composition.preedit.cursor
        if type(cursor) ~= "number" or cursor < 0 or cursor > #preedit
            or (cursor < #preedit and (preedit:byte(cursor + 1) & 0xc0) == 0x80) then
            cursor = #preedit
        end
        local prefix = preedit:sub(1, cursor)
        local caret = 0
        for _, cp in utf8.codes(prefix) do caret = caret + (cp > 0xffff and 2 or 1) end
        local scroll = math.max(0, measure(prefix, s).width - math.max(1, w - 13))
        local children = {}
        local node = text(children, rect(4 - scroll, 4, math.max(w, metrics.width + 4), h - 8),
            preedit, s, 0x000000)
        node.caret = { position = caret, color = { red = 0x3f, green = 0xc0, blue = 0xc0, alpha = 255 } }
        nodes[#nodes + 1] = { Clip = { rect = rect(4, 4, w - 10, h - 8), children = children } }
        input = surface(1, w, h, nodes, {})
    end
    if count > 0 then
        local row, content = math.max(16, em), 0
        local widths = {}
        for i, candidate in ipairs(composition.candidates) do
            local m = measure(tostring(i) .. ":" .. candidate.text, s)
            widths[i] = m.width
            local extra = 0
            row = math.max(row, math.ceil(m.height) + 2)
            if s.show_comment and candidate.comment ~= "" then
                local comment = measure(candidate.comment, s)
                extra = comment.width + 8
                row = math.max(row, math.ceil(comment.height) + 2)
            end
            content = math.max(content, m.width + extra)
        end
        local label = measure("数字", s, 0.75)
        local label_w = math.max(32, label.width + 8)
        local label_h = math.max(14, math.ceil(label.height) + 2)
        local w = math.min(context.max_width, math.max(104, 72 + label_w, content + 19))
        local h = row * count + 1 + label_h + 10
        assert(y + h <= context.max_height, "ABC Lua content exceeds available height")
        border(nodes, 0, y, w, h)
        local label_y = y + row * count + 7
        text(nodes, rect((w - label_w) / 2, label_y, label_w, label_h),
            "数字", s, 0x000080, 255, "center", 0.75)
        for i, candidate in ipairs(composition.candidates) do
            local bounds = rect(4, y + 4 + (i - 1) * row, w - 8, row)
            local id = "candidate:" .. (i - 1)
            cells[#cells + 1] = { id = id, rect = bounds, enabled = true,
                action = { kind = "select", index = i - 1 } }
            hits[#hits + 1] = { id = id, rect = bounds }
            if pressed == id then fill(nodes, bounds.x, bounds.y, bounds.width, row, 0xa0a0a0) end
            local candidate_nodes = {}
            local comment = s.show_comment and candidate.comment ~= ""
            local tw = comment and math.min(widths[i], bounds.width) or bounds.width
            clipped_text(candidate_nodes, rect(4, bounds.y, tw, row), tostring(i) .. ":" .. candidate.text,
                s, i - 1 == composition.highlighted and highlight or 0x800080,
                i - 1 == composition.highlighted and highlight_alpha or 255)
            local left = 4 + tw + 8
            if comment and left < w - 4 then
                clipped_text(candidate_nodes, rect(left, bounds.y, w - 4 - left, row),
                    candidate.comment, s, 0x606060, 255, "trailing")
            end
            nodes[#nodes + 1] = { Clip = { rect = bounds, children = candidate_nodes } }
        end
        for i, x in ipairs { 4, 18, w - 32, w - 18 } do
            local down = i % 2 == 0
            local enabled = down and (composition.total_pages == 0 or composition.page + 1 < composition.total_pages)
                or (not down and composition.page > 0)
            local cell = { id = "page:" .. i, rect = rect(x, label_y + math.max(0, (label_h - 14) / 2), 14, 14),
                enabled = enabled, down = down, decorative = i <= 2,
                action = { kind = "page", down = down } }
            cells[#cells + 1] = cell
            hits[#hits + 1] = { id = cell.id, rect = cell.rect }
            arrow(nodes, cell)
        end
        width, y = math.max(width, w), y + h
    elseif mode then
        local side = math.min(context.max_width, context.max_height, math.max(40, em + 24))
        border(nodes, 0, 0, side, side)
        text(nodes, rect(4, 4, side - 8, side - 8), model.status.ascii_mode and "英" or "中",
            s, 0x800080, 255, "center")
        width, y = side, side
    end
    local panel = surface(mode and 3 or 2, width, y, nodes, hits)
    -- Layout policy stays here. Environment positions are physical pixels;
    -- scene dimensions are DIPs and use the renderer's ceiling convention.
    local env = context.environment
    local work, anchor, scale = env.work_area, env.anchor, env.scale
    local function size(surface)
        return math.ceil(surface.scene.size.width * scale), math.ceil(surface.scene.size.height * scale)
    end
    local function clamp(x, y, w, h)
        return { math.floor(math.max(work.x, math.min(x, work.x + work.width - w))),
            math.floor(math.max(work.y, math.min(y, work.y + work.height - h))) }
    end
    local function popup(surface)
        local w, h = size(surface)
        local p = model.panel_position or "follow"
        if p ~= "follow" then
            local dx, dy = math.max(0, work.width - w), math.max(0, work.height - h)
            local x = p:find("left") and 0 or (p:find("right") and dx or dx / 2)
            local y = p:find("top") and 0 or (p:find("bottom") and dy or dy / 2)
            return clamp(work.x + x, work.y + y, w, h)
        end
        local below = anchor.y + anchor.height
        return clamp(anchor.x, below + h > work.y + work.height and anchor.y - h or below, w, h)
    end
    if input then input.presentation.explicit_origin = popup(input) end
    if width > 0 then
        panel.presentation.explicit_origin = popup(panel)
        if input then
            local iw = size(input)
            local w, h = size(panel)
            local gap = math.ceil(8 * scale)
            local origin = input.presentation.explicit_origin
            local x, y = origin[1] + iw + gap, origin[2]
            if x + w > work.x + work.width then x = origin[1] - w - gap end
            panel.presentation.explicit_origin = clamp(x, y, w, h)
        end
        output.surfaces[#output.surfaces + 1] = panel
    end
    if input then output.surfaces[#output.surfaces + 1] = input end
    return output
end

function pointer(model, event, context)
    local hit
    for _, cell in ipairs(cells) do
        local b = cell.rect
        if type(event.surface) == "table" and event.surface.custom == 2
            and cell.enabled and event.x >= b.x and event.y >= b.y
            and event.x < b.x + b.width and event.y < b.y + b.height then
            hit = cell
            break
        end
    end
    local old, action = pressed, nil
    if event.kind == "press" then
        pressed = hit and hit.id or nil
    elseif event.kind == "release" then
        if hit and pressed == hit.id then action = hit.action end
        pressed = nil
    elseif event.kind == "click" then
        action = hit and hit.action or nil
        pressed = nil
    elseif event.kind == "leave" or event.kind == "cancel" then
        pressed = nil
    elseif event.kind == "move" and (not hit or hit.id ~= pressed) then
        pressed = nil
    elseif event.kind == "wheel" and hit and event.delta ~= 0 and #model.context.candidates > 0 then
        action = { kind = "move", down = event.delta < 0 }
    end
    return { graphics = old ~= pressed and render(model, context) or nil, action = action }
end
