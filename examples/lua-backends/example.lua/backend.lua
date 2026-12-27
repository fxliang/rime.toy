local function rect(x, y, width, height)
    return { x = x, y = y, width = width, height = height }
end

local function text_node(x, y, width, height, text, point, color, baseline)
    return {
        kind = "text",
        rect = rect(x, y, width, height),
        text = text or "",
        style = {
            font_face = "Microsoft YaHei UI",
            font_point = point,
            color = color,
            line_height = height,
            baseline = baseline,
        },
    }
end

function render(model, context)
    local has_content = model.preedit ~= "" or model.auxiliary ~= ""
        or #model.candidates > 0
    if not has_content then
        return {
            width = 0.0, height = 0.0, background = 0xffffff,
            background_alpha = 0,
            nodes = {}, hits = {},
        }
    end

    local has_candidates = #model.candidates > 0
    local natural_width
    if has_candidates then
        natural_width = 120.0
        for _, candidate in ipairs(model.candidates) do
            natural_width = math.max(natural_width,
                52.0 + (candidate.text_width or 0) + (candidate.comment_width or 0))
        end
    else
        natural_width = math.max(
            (model.preedit_width or 0) + 24.0,
            (model.auxiliary_width or 0) + 24.0)
    end
    local width = math.min(natural_width, context.max_width)
    local nodes = {}
    local hits = {}
    local margin_x = 12
    local margin_top = 12
    local margin_bottom = 6
    local content_spacing = 6
    local hilite_padding_x = 4
    local hilite_padding_y = 3
    local candidate_spacing = 4
    local y = margin_top
    local shadow_node
    local panel_node = {
        kind = "fill",
        rect = rect(6, 2, width - 12, 1),
        color = 0xffffff,
        alpha = 225,
        radius = 8,
    }
    if has_candidates then
        shadow_node = {
            kind = "shadow",
            rect = rect(6, 2, width - 12, 1),
            color = 0x000000,
            alpha = 72,
            blur = 12,
            offset_x = 0,
            offset_y = 4,
            radius = 8,
        }
        table.insert(nodes, shadow_node)
    end
    table.insert(nodes, panel_node)
    if model.preedit ~= "" then
        local preedit_height = math.max(1, model.preedit_height or context.font_point * 1.35)
        table.insert(nodes, text_node(margin_x, y, width - 2 * margin_x,
            preedit_height,
            model.preedit, context.font_point, 0x202020,
            model.preedit_baseline))
        y = y + preedit_height
    end
    if model.auxiliary ~= "" then
        local auxiliary_height = math.max(1, model.auxiliary_height or 11 * 1.35)
        table.insert(nodes, text_node(margin_x, y, width - 2 * margin_x,
            auxiliary_height,
            model.auxiliary, 11, 0x666666,
            model.auxiliary_baseline))
        y = y + auxiliary_height
    end

    if has_candidates then
        if model.preedit ~= "" or model.auxiliary ~= "" then
            y = y + content_spacing
        end
        for index, candidate in ipairs(model.candidates) do
            local zero_index = index - 1
            local row_height = math.max(
                candidate.text_height or context.font_point * 1.35,
                candidate.comment_height or 11 * 1.35)
            local row_box_height = row_height + 2 * hilite_padding_y
            local row_x = margin_x
            if zero_index == model.highlighted then
                table.insert(nodes, {
                    kind = "fill",
                    rect = rect(row_x, y, width - 2 * row_x, row_box_height),
                    color = 0xddeeff,
                    radius = 4,
                })
            end
            local text_y = y + hilite_padding_y
                + (row_height - (candidate.text_height or row_height)) / 2
            local comment_y = y + hilite_padding_y
                + (row_height - (candidate.comment_height or row_height)) / 2
            table.insert(nodes, text_node(row_x, text_y, 24, row_height,
                candidate.label, context.font_point, 0x202020,
                candidate.text_baseline))
            local text_x = row_x + 24 + hilite_padding_x
            local text_width = math.min(candidate.text_width or 120,
                width - text_x - margin_x)
            local comment_x = text_x + text_width + hilite_padding_x
            local comment_width = math.max(0, width - comment_x - margin_x)
            table.insert(nodes, text_node(text_x, text_y, text_width,
                candidate.text_height or row_height,
                candidate.text, context.font_point, 0x202020,
                candidate.text_baseline))
            table.insert(nodes, text_node(comment_x, comment_y, comment_width,
                candidate.comment_height or row_height,
                candidate.comment, 11, 0x666666,
                candidate.comment_baseline))
            table.insert(hits, {
                id = tostring(zero_index),
                rect = rect(row_x, y, width - 2 * row_x, row_box_height),
                action = { kind = "select", index = zero_index },
            })
            y = y + row_box_height
            if index < #model.candidates then
                y = y + candidate_spacing
            end
        end
    end

    if shadow_node then
        shadow_node.rect = rect(6, 2, width - 12, y + margin_bottom - 2)
    end
    panel_node.rect = rect(6, 2, width - 12, y + margin_bottom - 2)

    return {
        width = width,
        height = y + margin_bottom,
        background = 0x000000,
        background_alpha = 0,
        nodes = nodes,
        hits = hits,
    }
end

function pointer(model, event, context)
    if event.kind == "wheel" then
        return {
            frame = nil,
            action = { kind = "page", down = event.delta < 0 },
        }
    end
    return { frame = nil, action = nil }
end
