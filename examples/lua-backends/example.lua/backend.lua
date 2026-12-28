local hits, pressed, revision = {}, nil, nil

local function rect(x, y, width, height)
    return { x=x, y=y, width=math.max(0,width), height=math.max(0,height) }
end
local function color(rgb, alpha)
    return {red=(rgb>>16)&255,green=(rgb>>8)&255,blue=rgb&255,alpha=alpha or 255}
end
local function measure(text, point)
    return renderer.measure_layout {text=text,font={family="Microsoft YaHei UI",point_size=point}}
end
local function text(nodes, bounds, value, point, rgb, metrics)
    nodes[#nodes+1]={Text={rect=bounds,text=value,font={family="Microsoft YaHei UI",point_size=point},
        color=color(rgb),line_spacing={height=bounds.height,baseline=metrics.baseline}}}
end
function render(model, context)
    if revision~=model.revision then pressed,revision=nil,model.revision end
    hits={}
    local c=model.context
    if model.status.disabled or (c.preedit.value=="" and c.auxiliary.value=="" and #c.candidates==0) then
        return {surfaces={}}
    end
    local point=context.settings.font_point
    local preedit,auxiliary=measure(c.preedit.value,point),measure(c.auxiliary.value,11)
    local rows,width={},math.max(120,preedit.width+24,auxiliary.width+24)
    for _,candidate in ipairs(c.candidates) do
        local primary,comment=measure(candidate.text,point),measure(candidate.comment,11)
        rows[#rows+1]={primary=primary,comment=comment}
        width=math.max(width,52+primary.width+comment.width)
    end
    width=math.min(width,context.max_width)
    local transparent=renderer.capabilities().transparent_surfaces
    local nodes,y={},12
    local panel={rect=rect(0,0,width,1),color=color(0xffffff,168),corner_radius=8}
    nodes[#nodes+1]={FillRect=panel}
    for _,entry in ipairs{{c.preedit.value,preedit,point,0x202020},{c.auxiliary.value,auxiliary,11,0x666666}} do
        if entry[1]~="" then
            text(nodes,rect(12,y,width-24,math.max(1,entry[2].height)),entry[1],entry[3],entry[4],entry[2])
            y=y+math.max(1,entry[2].height)
        end
    end
    if #c.candidates>0 and (c.preedit.value~="" or c.auxiliary.value~="") then y=y+6 end
    for i,candidate in ipairs(c.candidates) do
        local row=rows[i]
        local height=math.max(row.primary.height,row.comment.height,1)+6
        local bounds=rect(12,y,width-24,height)
        hits[#hits+1]={id=tostring(i-1),rect=bounds,index=i-1}
        if i-1==c.highlighted or pressed==i-1 then
            nodes[#nodes+1]={FillRect={rect=bounds,color=color(pressed==i-1 and 0xaaccee or 0xddeeff),corner_radius=4}}
        end
        text(nodes,rect(12,y+3,24,height-6),candidate.label,point,0x202020,row.primary)
        local tw=math.min(row.primary.width,math.max(0,width-52))
        text(nodes,rect(40,y+3,tw,height-6),candidate.text,point,0x202020,row.primary)
        text(nodes,rect(44+tw,y+3,width-56-tw,height-6),candidate.comment,11,0x666666,row.comment)
        y=y+height+(i<#c.candidates and 4 or 0)
    end
    local height=math.min(y+6,context.max_height)
    panel.rect=rect(0,0,width,height)
    local regions={}
    for _,hit in ipairs(hits) do regions[#regions+1]={id=hit.id,rect=hit.rect} end
    return {surfaces={{id="main",
        scene={size={width=width,height=height},background=color(0,transparent and 0 or 255),
            nodes=nodes,hit_regions=regions},
        presentation={size={width,height},input_position=context.environment.anchor,
            panel_position=model.panel_position,scale=context.environment.scale}}}}
end
function pointer(model, event, context)
    local hit
    if event.surface=="main" then
        for _,cell in ipairs(hits) do
            local b=cell.rect
            if event.x>=b.x and event.y>=b.y and event.x<b.x+b.width and event.y<b.y+b.height then hit=cell.index;break end
        end
    end
    local before,action=pressed,nil
    if event.kind=="press" then pressed=hit
    elseif event.kind=="release" then
        if hit~=nil and pressed==hit then action={kind="select",index=hit} end
        pressed=nil
    elseif event.kind=="click" and hit~=nil then action={kind="select",index=hit}
    elseif event.kind=="cancel" or event.kind=="leave" or (event.kind=="move" and hit~=pressed) then pressed=nil
    elseif event.kind=="wheel" and event.delta~=0 and #model.context.candidates>0 then
        local c=model.context
        local down=event.delta<0
        if (down and (c.total_pages==0 or c.page+1<c.total_pages)) or (not down and c.page>0) then
            action={kind="page",down=down}
        end
    end
    return {graphics=before~=pressed and render(model,context) or nil,action=action}
end
