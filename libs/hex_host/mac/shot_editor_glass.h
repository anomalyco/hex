// The real glass over the screenshot editor: one piece for each group in the toolbar and one for whichever popover
// is open, with the pill that slides under the tool in hand.
#ifndef HEX_SHOT_EDITOR_GLASS_H
#define HEX_SHOT_EDITOR_GLASS_H

#define HG_PANES HexSePanes
#include "hex_glass_panes.h"
#import "shot_editor_popups.h"

enum { SE_POPOVER = SE_PLATE_COUNT, SE_GLASS_COUNT };
static const HgPaneSpec SE_GLASS[SE_GLASS_COUNT] = { { HG_FROSTED, 0.0 }, { HG_FROSTED, 0.0 }, { HG_FROSTED, 0.0 }, { HG_FROSTED, 0.0 }, { HG_FROSTED, HG_TINT_SHEET } };

static inline CALayer *se_tool_pill(HexSePanes *panes) {
    CALayer *l = hg_still([CALayer layer]);
    l.backgroundColor = hg_ink(panes->dark, panes->dark ? HG_ON : HG_ON * 0.62).CGColor;
    l.cornerRadius = SE_ROW_COMPACT * 0.5;
    l.zPosition = -1.0;
    [panes->glass[SE_PLATE_TOOLS].content.layer addSublayer:l];
    return l;
}
static inline void se_slide_pill(CALayer *l, SeTool tool) {
    CGRect to = CGRectMake(SE_PLATE_IN + (CGFloat)tool * SE_ROW_COMPACT, SE_PLATE_IN, SE_ROW_COMPACT, SE_ROW_COMPACT);
    if (CGRectEqualToRect(l.frame, to)) return;
    BOOL first = CGRectIsEmpty(l.frame);
    CGPoint from = l.presentationLayer ? l.presentationLayer.position : l.position;
    l.frame = to;
    if (!first && !hg_reduce_motion()) [l addAnimation:hg_spring_to(@"position.x", HG_C_MOVE, @(from.x), @(l.position.x)) forKey:@"x"];
}

#endif // HEX_SHOT_EDITOR_GLASS_H
