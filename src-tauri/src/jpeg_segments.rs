//! JPEG 段表遍历的唯一实现。
//!
//! 以前有三份各自手写的遍历循环（`exif::extract_jpeg_exif`、
//! `compress::collect_jpeg_segments`、`compress::jpeg_component_count`），其中三处
//! 把 `0xFF` 填充字节与 RSTn 并列处理成「两个字节的独立标记」（`pos += 2`）。
//! 但 `0xFF` 填充只占**一个**字节：遇到 `FF FF E1`（合法写入器会在段之间补
//! `0xFF`）时 `pos` 会落到真正的标记字节 `0xE1` 上，下一轮 `bytes[pos] != 0xFF`
//! 直接 break——EXIF 与 ICC 从此读不到，朝向与颜色空间信息静默丢失（竖拍横躺、
//! 广色域偏色），而且没有任何报错。
//!
//! 这里只留一份正确的遍历，其余位置全部调用它；新增「读 JPEG 段」的需求也请
//! 走这里，别再写第五份。

/// 一个 JPEG 段在源字节里的位置。
///
/// `start..end` 覆盖包含 `FF marker` 与段长的完整段（SOS 例外，见 `marker`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SegmentSpan {
    /// 标记码（`FF` 之后的那个字节）
    pub marker: u8,
    pub start: usize,
    /// 结束位置（不含）。SOS 段的 `end` 是扫描数据末尾（也就是整个缓冲区末尾）。
    pub end: usize,
}

const MARKER_SOS: u8 = 0xDA;
const MARKER_EOI: u8 = 0xD9;
const MARKER_SOI: u8 = 0xD8;
const MARKER_TEM: u8 = 0x01;

fn starts_with_soi(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == MARKER_SOI
}

/// 遍历 SOI 到 SOS 之间的所有段。
///
/// 无效或截断的段会让遍历提前结束（返回已经走完的部分），不会 panic。
pub fn walk(bytes: &[u8]) -> Vec<SegmentSpan> {
    let mut spans = Vec::new();
    if !starts_with_soi(bytes) {
        return spans;
    }

    let mut pos = 2usize;
    while pos + 2 <= bytes.len() {
        if bytes[pos] != 0xFF {
            break;
        }

        let marker = bytes[pos + 1];
        // 填充字节只占一个字节：跳过它继续找真正的标记
        if marker == 0xFF {
            pos += 1;
            continue;
        }
        // 无长度字段的独立标记
        if marker == MARKER_SOI || marker == MARKER_TEM || (0xD0..=0xD7).contains(&marker) {
            spans.push(SegmentSpan {
                marker,
                start: pos,
                end: pos + 2,
            });
            pos += 2;
            continue;
        }
        if marker == MARKER_EOI {
            spans.push(SegmentSpan {
                marker,
                start: pos,
                end: bytes.len(),
            });
            break;
        }
        if marker == MARKER_SOS {
            // 扫描数据一直到最后，不再逐段解析
            spans.push(SegmentSpan {
                marker,
                start: pos,
                end: bytes.len(),
            });
            break;
        }

        if pos + 4 > bytes.len() {
            break;
        }
        let length = ((bytes[pos + 2] as usize) << 8) | bytes[pos + 3] as usize;
        if length < 2 || pos + 2 + length > bytes.len() {
            break;
        }

        spans.push(SegmentSpan {
            marker,
            start: pos,
            end: pos + 2 + length,
        });
        pos += 2 + length;
    }

    spans
}

/// 取第一个指定标记的完整段字节。
pub fn first_segment(bytes: &[u8], marker: u8) -> Option<&[u8]> {
    walk(bytes)
        .into_iter()
        .find(|span| span.marker == marker)
        .map(|span| &bytes[span.start..span.end])
}

/// 段载荷（去掉 `FF marker` 与两字节段长）。
pub fn payload<'a>(bytes: &'a [u8], span: &SegmentSpan) -> &'a [u8] {
    let payload_start = (span.start + 4).min(span.end);
    &bytes[payload_start..span.end]
}

/// 读出 JPEG 的实际像素尺寸（SOF 帧头）。
pub fn frame_size(bytes: &[u8]) -> Option<(u32, u32)> {
    for span in walk(bytes) {
        if !is_frame_header(span.marker) {
            continue;
        }
        let body = payload(bytes, &span);
        // SOF 载荷至少 6 字节：精度 1 + 高 2 + 宽 2 + 分量数 1
        if body.len() < 6 {
            return None;
        }
        let height = ((body[1] as u32) << 8) | body[2] as u32;
        let width = ((body[3] as u32) << 8) | body[4] as u32;
        return Some((width, height));
    }

    None
}

/// SOF 段里的通道数（1 = 灰度，3 = RGB/YCbCr，4 = CMYK）。
pub fn component_count(bytes: &[u8]) -> Option<u8> {
    for span in walk(bytes) {
        if !is_frame_header(span.marker) {
            continue;
        }
        let body = payload(bytes, &span);
        return body.get(5).copied();
    }

    None
}

fn is_frame_header(marker: u8) -> bool {
    // SOF0~SOF15，剔除 DHT(0xC4)、JPG(0xC8)、DAC(0xCC)
    (0xC0..=0xCF).contains(&marker) && marker != 0xC4 && marker != 0xC8 && marker != 0xCC
}

/// 原地清除 JPEG 的元数据段，不重新编码像素。
///
/// 保留 `APP0`(JFIF) 与 `APP14`(Adobe)：前者是基础标识，后者决定 CMYK/YCCK 的
/// 颜色变换，删了会让部分看图软件把颜色解错。其余 `APP1..APP13`、`APP15` 与
/// `COM` 全部丢掉——那是 EXIF（含 GPS）、XMP、ICC 与厂商私有段所在的位置。
///
/// 注意：本函数**不处理朝向**。调用方若要清除元数据，必须先把像素转正，否则
/// 丢掉 EXIF 的 Orientation 后画面会躺倒。
pub fn strip_metadata(bytes: &[u8]) -> Vec<u8> {
    if !starts_with_soi(bytes) {
        return bytes.to_vec();
    }

    let spans = walk(bytes);
    let mut result = Vec::with_capacity(bytes.len());
    result.extend_from_slice(&bytes[..2]);

    let mut cursor = 2usize;
    for span in spans.iter().filter(|span| span.start >= 2) {
        // 段之间的空隙（填充字节）原样保留，避免改动无关字节
        if span.start > cursor {
            result.extend_from_slice(&bytes[cursor..span.start]);
        }

        let keep = match span.marker {
            0xE1..=0xED | 0xEF | 0xFE => false,
            0xE0 | 0xEE => true,
            _ => true,
        };
        if keep {
            result.extend_from_slice(&bytes[span.start..span.end]);
        }
        cursor = span.end;

        if span.marker == MARKER_SOS {
            break;
        }
    }

    if cursor < bytes.len() {
        result.extend_from_slice(&bytes[cursor..]);
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 构造一个最小可解析的 JPEG 头：SOI + 若干段 + SOS 尾巴。
    fn jpeg(segments: &[(u8, &[u8])]) -> Vec<u8> {
        let mut bytes = vec![0xFF, 0xD8];
        for (marker, body) in segments {
            bytes.push(0xFF);
            bytes.push(*marker);
            let length = (body.len() + 2) as u16;
            bytes.extend_from_slice(&length.to_be_bytes());
            bytes.extend_from_slice(body);
        }
        bytes.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x02, 0x11, 0x22]);
        bytes
    }

    fn exif_body() -> Vec<u8> {
        let mut body = b"Exif\0\0".to_vec();
        body.extend_from_slice(&[0x4D, 0x4D, 0x00, 0x2A]);
        body.extend_from_slice(&[0x00, 0x00, 0x00, 0x08]);
        body
    }

    fn sof_body(width: u16, height: u16, components: u8) -> Vec<u8> {
        let mut body = vec![8];
        body.extend_from_slice(&height.to_be_bytes());
        body.extend_from_slice(&width.to_be_bytes());
        body.push(components);
        body
    }

    #[test]
    fn walks_plain_segments() {
        let exif = exif_body();
        let sof = sof_body(640, 480, 3);
        let bytes = jpeg(&[(0xE1, &exif), (0xC0, &sof)]);
        let markers: Vec<u8> = walk(&bytes).iter().map(|span| span.marker).collect();
        assert_eq!(markers, vec![0xE1, 0xC0, 0xDA]);
    }

    #[test]
    fn tolerates_fill_bytes() {
        // FF FF E1 ... ：段之间多一个填充 0xFF 是合法写法
        let exif = exif_body();
        let mut bytes = vec![0xFF, 0xD8];
        bytes.push(0xFF); // 填充
        bytes.extend_from_slice(&[0xFF, 0xE1]);
        bytes.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
        bytes.extend_from_slice(&exif);
        bytes.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x02, 0x11, 0x22]);

        let markers: Vec<u8> = walk(&bytes).iter().map(|span| span.marker).collect();
        assert_eq!(markers, vec![0xE1, 0xDA]);
        // 段本身从填充字节之后开始：`FF FF E1` 里第一个 FF 是填充，不是段头
        let segment = first_segment(&bytes, 0xE1).expect("EXIF 段应被找到");
        assert_eq!(segment.len(), exif.len() + 4);
        assert_eq!(&segment[..2], &[0xFF, 0xE1]);
    }

    #[test]
    fn reads_frame_size_and_components() {
        let sof = sof_body(1024, 768, 3);
        let bytes = jpeg(&[(0xC0, &sof)]);
        assert_eq!(frame_size(&bytes), Some((1024, 768)));
        assert_eq!(component_count(&bytes), Some(3));
    }

    #[test]
    fn truncated_frame_header_is_rejected() {
        // 段长 2 的 SOF：载荷不足，直接返回 None 而不是越界读
        let bytes = vec![0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x02, 0x11, 0x22];
        assert_eq!(frame_size(&bytes), None);
    }

    #[test]
    fn strips_exif_and_icc_but_keeps_jfif() {
        let exif = exif_body();
        let jfif = vec![b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0];
        let icc = b"ICC_PROFILE\0".to_vec();
        let bytes = jpeg(&[(0xE0, &jfif), (0xE1, &exif), (0xE2, &icc)]);
        let stripped = strip_metadata(&bytes);
        let markers: Vec<u8> = walk(&stripped).iter().map(|span| span.marker).collect();
        assert_eq!(markers, vec![0xE0, 0xDA]);
        assert_eq!(first_segment(&stripped, 0xE1), None);
    }

    #[test]
    fn non_jpeg_input_is_returned_unchanged() {
        let bytes = b"not a jpeg".to_vec();
        assert_eq!(strip_metadata(&bytes), bytes);
        assert!(walk(&bytes).is_empty());
    }
}
