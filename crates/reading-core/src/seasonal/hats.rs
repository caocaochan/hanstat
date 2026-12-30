//! Pixel-art headwear, one per season: rows of palette keys, a space is clear.

pub(super) struct Hat {
    /// The cell that lands on the design's brim point.
    pub anchor: (u8, u8),
    pub rows: &'static [&'static str],
    pub palette: &'static [(u8, u32)],
}

impl Hat {
    pub fn width(&self) -> usize {
        self.rows.iter().map(|row| row.len()).max().unwrap_or(0)
    }

    /// The art as palette keys, `percent` of its drawn size: width, height, cells.
    /// Rounding the steps with Scale2x first keeps outlines whole at sizes between
    /// the round ones, where plain sampling would leave pixels of uneven width.
    pub fn scaled(&self, percent: usize) -> (usize, usize, Vec<u8>) {
        let (width, height) = (self.width(), self.rows.len());
        let mut cells = Vec::with_capacity(width * height);
        for row in self.rows {
            cells.extend(row.bytes());
            cells.resize(cells.len().next_multiple_of(width), b' ');
        }
        if percent == 100 {
            return (width, height, cells);
        }
        let cells = scale2x(&scale2x(&cells, width), width * 2);
        let (out_width, out_height) = (
            (width * percent).div_ceil(100),
            (height * percent).div_ceil(100),
        );
        // The middle of each new pixel, on the art drawn four times as large.
        let source = |i: usize, size: usize| ((2 * i + 1) * 200 / percent).min(size * 4 - 1);
        let out = (0..out_height)
            .flat_map(|y| (0..out_width).map(move |x| (x, y)))
            .map(|(x, y)| cells[source(y, height) * width * 4 + source(x, width)])
            .collect();
        (out_width, out_height, out)
    }
}

/// Doubles pixel art and rounds its corners (the Scale2x rules).
fn scale2x(cells: &[u8], width: usize) -> Vec<u8> {
    let height = cells.len() / width;
    let mut out = vec![b' '; cells.len() * 4];
    for y in 0..height {
        for x in 0..width {
            let i = y * width + x;
            let up = if y > 0 { cells[i - width] } else { b' ' };
            let left = if x > 0 { cells[i - 1] } else { b' ' };
            let right = if x + 1 < width { cells[i + 1] } else { b' ' };
            let down = if y + 1 < height {
                cells[i + width]
            } else {
                b' '
            };
            let corner = |a: u8, b: u8| {
                if a == b && up != down && left != right {
                    a
                } else {
                    cells[i]
                }
            };
            let o = y * width * 4 + x * 2;
            out[o] = corner(left, up);
            out[o + 1] = corner(right, up);
            out[o + width * 2] = corner(left, down);
            out[o + width * 2 + 1] = corner(right, down);
        }
    }
    out
}

/// 虎头帽: the red tiger cap of the Spring Festival.
pub(super) const TIGER: Hat = Hat {
    anchor: (18, 22),
    rows: &[
        "    #####                  #####",
        "   #rrrrr#                #rrrrr#",
        "  #rrrrrrr#  ##########  #rrrrrrr#",
        " #rrrrwrrrr##ryyyyyyyyr##rrrrwrrrr#",
        " #rrwwwwwrrrrrrrryyrrrrrrrrwwwwwrr#",
        " #rrwpppwrrrrrryyyyyyrrrrrrwpppwrr#",
        " #rrwppphrrrrrrrryyrrrrrrrrrpppwrr#",
        " #rrwpphhrrrrryyyyyyyyrrrrrrsppwrr#",
        "  #rrwhhgggggrrrrrrrrrrrgggggswrr#",
        "   #rhhghyyyrgrrrrrrrrrgryyysgsr#",
        "    #hhhhrrrrrrrrrrrrrrrrrrrsss#",
        "   #yhhhwwwwrrrrrrrrrrrrwwwwsssy#",
        "   #hyhwww##wrrrpppprrrww##wwsys#",
        "   #rrrww###wrrpppppprrw###wwsss#",
        "   #rrrww###wrrrpppprrrw###wwsss#",
        "   #ryrrww#wrrrrr##rrrrrw#wwssys#",
        "  #ryrrrrrrrrrrr#rr#rrrrrrrrsssys#",
        "   #wwrrrwwrrywwrrrwwyyrwwrrswws#",
        "   #ssswwwwwwwwwwwwwwwwwwwwwwsss#",
        "  #wwwwwwwwwwwwwwwwwwwwwwwwwwwwww#",
        " #wwwwwwwwwwwwwwwwwwwwwwwwwwwwwwww#",
        "  #wwwwwwwwwwwwwwwwwwwwwwwwwwwwww#",
        "   ####bwwbbbwwbbbwwbbbwwbbbw####",
        "       ######################",
    ],
    palette: &[
        (b'#', 0x301c30),
        (b'r', 0xdc3340),
        (b'h', 0xff7a66),
        (b's', 0xa91d3c),
        (b'y', 0xffcf4a),
        (b'g', 0x3fa67c),
        (b'w', 0xfffdf6),
        (b'b', 0xd9d3ea),
        (b'p', 0xff9fb0),
    ],
};

/// A cherry sprig at the side of the hair or on the brim.
pub(super) const BLOSSOM: Hat = Hat {
    anchor: (17, 14),
    rows: &[
        "     ####      ###",
        "    #pppp#   ##lll#",
        "    #ppppp###lldll#",
        "  ###ppwpp#llldll#",
        " #pppppppppppdll#",
        " #pppppppppppll#",
        "#pppwppmppwppp#",
        " #ppppmympppp####",
        " #ppppqmqqqqp#ppp#",
        "  #qqqqqqqqqpppwpp#",
        "  #qqwqqqwqpppppppp#",
        "  #qqqqqqqqpwpmypwp#",
        "  #lqqq#qqq#ppmmqqp#",
        "  #ldll#####qwqqwq#",
        " #ldlll#   #qqqqqq#",
        " #lllll#    #q##q#",
        "  #####      #  #",
    ],
    palette: &[
        (b'#', 0x5a2740),
        (b'p', 0xffc2d6),
        (b'q', 0xf79abb),
        (b'w', 0xfff1f5),
        (b'm', 0xe0557f),
        (b'y', 0xffd75e),
        (b'l', 0x8fce74),
        (b'd', 0x4f9a5a),
    ],
};

/// A small lotus leaf with a flower: a pin, since summer is long.
pub(super) const LOTUS: Hat = Hat {
    anchor: (16, 12),
    rows: &[
        "    #######",
        "   ##kkkhll#",
        "  #k#kkkhlll#",
        " #kkk#lhllhhl#",
        " #kkklhllhhll#",
        " #hhhhhhhllls#",
        " #kllllhlhhhh#",
        " #llhhlhhlss#w#",
        " #lhlllhsh#s#p# #",
        "  #lllhss#w##p##w#",
        "   ##lhs##pw#p#wp##",
        "     ####w#ppppp#w#",
        "        #ppqpqpqpp#",
        "         #qqqyqqq#",
        "          #######",
    ],
    palette: &[
        (b'#', 0x17402f),
        (b'l', 0x5bb562),
        (b'k', 0x7ccd6f),
        (b'h', 0xb9e88b),
        (b's', 0x38884f),
        (b'w', 0xfff1f5),
        (b'p', 0xffb3cf),
        (b'q', 0xef7fa9),
        (b'y', 0xffd75e),
    ],
};

/// The jade rabbit’s ears on a soft band.
pub(super) const RABBIT: Hat = Hat {
    anchor: (17, 23),
    rows: &[
        "       #",
        "      #w##                ##",
        "     #wwww#              #ww###",
        "    #wwwwww#            #wwwwww#",
        "    #wwwwww#           #wwwwwww#",
        "    #wwppww#           #wwwwwwww#",
        "   #bwwppww#          #wwwwwwwwww#",
        "   #bwwppww#          #wwwwwwwwww#",
        "   #bwwppwww#         #wwppwwwbww#",
        "   #bwwpppww#        #wwwpppwbbbw#",
        "   #bwppppww#        #wwwpppwbwbw#",
        "   #bwppppww#        #wwppppwb#bw#",
        "   #bwppppww#        #wwppppwb###",
        "   #bwwpppww#        #wwppppwb#",
        "   #bwwpppww#        #wwpppwwb#",
        "   #bwwpppww#        #wwpppwwb#",
        "    #wwpppww#        #wwpppww#",
        "    #wwpppww###      #wwpppww#",
        "    #wwppyyw#ll#######wwpppww#",
        "    #wwwyyyylldwwwwwwwwwwwwww#",
        "     ###yooywwwwwwwwwwwwww###",
        "    ##wwwyywww######wwwwwwww##",
        "   #wbwwbb####      ####bbwwbw#",
        "  #wbbww##              ##wwbbw#",
        "   #####                  #####",
    ],
    palette: &[
        (b'#', 0x3d2c4a),
        (b'w', 0xfffcf8),
        (b'b', 0xd8d2ea),
        (b'p', 0xffb3c4),
        (b'y', 0xffd35c),
        (b'o', 0xf09a2c),
        (b'l', 0x7fc07a),
        (b'd', 0x4d9460),
    ],
};

/// A maple-leaf pin with a ginkgo leaf and berries.
pub(super) const MAPLE: Hat = Hat {
    anchor: (17, 14),
    rows: &[
        "       #",
        "      #h#",
        "   # #hhr# #  ##",
        "  #h##hor##r##wb#",
        " ##hhhhorrrr##bbb###",
        "#hhhhhhorrrrrr#b#bwb#",
        " #hhohhorrorr# ##bbb#",
        "  #hhohororr### ##b#",
        " #hhhhooorrrsyy#yyy#",
        "#hhhhrrorrrsssyyyyyy#",
        " ###rrrorssyygyyygyy#",
        "  #r###o###syygygyy#",
        "   #  #o#  ##yygyy#",
        "      #o#    #ygy#",
        "       #      #g#",
        "              #g#",
        "               #",
    ],
    palette: &[
        (b'#', 0x45191f),
        (b'h', 0xf4803c),
        (b'r', 0xdc4b30),
        (b's', 0xad3132),
        (b'o', 0xffc56b),
        (b'y', 0xffcf4d),
        (b'g', 0xd98f25),
        (b'b', 0xc9273f),
        (b'w', 0xffb3b3),
    ],
};

/// A witch hat with a crooked tip.
pub(super) const WITCH: Hat = Hat {
    anchor: (21, 22),
    rows: &[
        "                     ########",
        "                    #rsssssss##",
        "                   #hrrssssssss#",
        "                  #hhrrsssssssss#",
        "                ##hhrrrrsssssssss#",
        "               #hhhhrrrrsssssssss#",
        "               #hhhhrrrrrs#####sss#",
        "              #hhhhrrrrrrss#   ###",
        "              #hhhhrrrrrrys#",
        "             #hhhhhrrrrryyy#",
        "             #hhhhrrrrrrryss#",
        "            #hhhhhrrrrrrrrrs#",
        "            #hhhhhrrrrrrrrrs#",
        "           #hhhhhrrrrrrrrrrss#",
        "           #hhhhhrrrrrrrrrrrss#",
        "          #hhhhhhyyyyyyyrrrrss#",
        "     ######ooooooyy###yyoooooos######",
        "  ###hhhhhhooooooy#####yooooooorrrrss###",
        " #rrrrrrrroooooooyy###yyooooooorrrrsssss#",
        "#rrrrrrrrrqqqqqqqyyyyyyyqqqqqqqqrrrssssss#",
        "#rrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrssssss#",
        " #ssssssssssssssssssssssssssssssssssssss#",
        "  ###ssssssssssssssssssssssssssssssss###",
        "     #####ssssssssssssssssssssss#####",
        "          ######################",
    ],
    palette: &[
        (b'#', 0x1f1230),
        (b'r', 0x6a48a8),
        (b'h', 0x9672d6),
        (b's', 0x472c7c),
        (b'o', 0xff9a3c),
        (b'q', 0xdd6a23),
        (b'y', 0xffd866),
    ],
};

/// The Santa hat of December.
pub(super) const SANTA: Hat = Hat {
    anchor: (14, 22),
    rows: &[
        "              #######",
        "           ###rrrrrrr###",
        "         ##rhhhhrrrrrrrr##",
        "        #rhhhhrrrrrrrrrrrr#",
        "       #rhhhrrrrrrrrrrrrrrr#",
        "      #rhhrrrrrrrrrrrrrrrrrr#",
        "     #rhhrrrrrrrrrrrrrrrsrrrr#",
        "     #rhrrrrrrrrrrrrrrrs#srrr#",
        "    #rhhrrrrrrrrrrrrrrrs##srrr#",
        "    #rhrrrrrrrrrrrrrrrrrs##srr#",
        "   #rhhrrrrrrrrrrrrrrrrrs# ######",
        "   #rhrrrrrrrrrrrrrrrrrrrs##wwwww#",
        "  #rhhrrrrrrrrrrrrrrrrrrrs#wwwwwww#",
        "  #rhrrrrrrrrrrrrrrrrrrrss#wwwwwww#",
        "  #rrrssssssssssssssssssss#wwwwwwb#",
        "  #sss##################ss#bwwwbbb#",
        " ######wwwwwwwwwwwwwwww####bbbbb#",
        "#wwwwwwwwwwwwwwwwwwwwwwwww######",
        "#wwwwwwwwwwwwwwwwwwwwwwwwwww#",
        "#wwwwwwwwwwwwwwwwwwwwwwwwwwb#",
        "#bwwwwbbbbbbbbbbbbbbwwwbbbbb#",
        " #bbbb##################bbb#",
        "  ####                  ###",
    ],
    palette: &[
        (b'#', 0x301c30),
        (b'h', 0xff7369),
        (b'r', 0xde2a3f),
        (b's', 0x9c1737),
        (b'w', 0xfffdf6),
        (b'b', 0xcad9f0),
    ],
};
