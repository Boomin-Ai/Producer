//! Set artwork is stored locally. Model context uses downsampled previews.
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use image::{codecs::jpeg::JpegEncoder, DynamicImage, ImageFormat};
use producer_production_contract::{Asset, AssetKind};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, io::{Cursor, Read, Write}, path::{Path,PathBuf}};

#[derive(Clone)]
pub struct Attachment {
    pub name: String,
    pub asset: Option<(String,Asset)>,
    preview: String,
}
impl Attachment {
    pub fn content(&self)->[Value;2] {
        let asset=self.asset.as_ref().map(|(id,_)|id);
        [json!({"type":"input_text","text":json!({"name":self.name,"purpose":if asset.is_some(){"production"}else{"inspiration"},"assetId":asset}).to_string()}),
         json!({"type":"input_image","image_url":self.preview,"detail":"auto"})]
    }
}
pub fn load(path:PathBuf,production:bool,root:&Path)->Result<Attachment>{
    let limit=12*1024*1024;
    let mut bytes=Vec::new();
    fs::File::open(&path)?.take(limit+1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64<=limit,"Choose an image smaller than 12 MB.");
    decode(bytes, path.file_name().context("Missing image name")?.to_string_lossy().into_owned(), production, root)
}

// Only an explicitly configured artwork credential enables separately billed requests.
pub async fn request_art(key: &str, prompt: &str) -> Result<Value> {
    let mut response = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(180))
        .build()?
        .post("https://api.openai.com/v1/images/generations")
        .bearer_auth(key.trim())
        .json(&json!({"model":"gpt-image-2.5-sunburst","prompt":prompt,"n":1,
            "size":"1536x1024","output_format":"png","quality":"medium"}))
        .send().await.context("Image request failed")?;
    ensure!(response.status().is_success(), "Image API returned {}", response.status());
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(body.len() + chunk.len() <= 17 * 1024 * 1024, "Artwork response too large");
        body.extend_from_slice(&chunk);
    }
    Ok(serde_json::from_slice(&body)?)
}

pub fn generated(output: &Value, root: &Path) -> Result<Attachment> {
    let result = output.pointer("/data/0/b64_json").and_then(Value::as_str)
        .context("No image returned")?;
    ensure!(result.len() <= 16 * 1024 * 1024, "Generated image exceeds 12 MB");
    decode(STANDARD.decode(result)?, "Generated set artwork".into(), true, root)
}

fn decode(mut bytes: Vec<u8>, name: String, production: bool, root: &Path) -> Result<Attachment> {
    let format=image::guess_format(&bytes)?;
    ensure!(matches!(format,ImageFormat::Png|ImageFormat::Jpeg|ImageFormat::WebP|ImageFormat::Gif),"Choose a PNG, JPEG, WebP or GIF image.");
    let (w,h)=image::ImageReader::with_format(Cursor::new(&bytes),format).into_dimensions()?;
    ensure!(u64::from(w)*u64::from(h)<=24_000_000,"Image is too large to preview.");
    if production {ensure!(w<=4096 && h<=4096 && u64::from(w)*u64::from(h)<=8_388_608,"This image exceeds the set texture budget.");}
    let decoded=image::load_from_memory_with_format(&bytes,format)?;
    let preview=decoded.thumbnail(768,768).to_rgb8();
    let mut jpeg=Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg,70).encode_image(&preview)?;
    ensure!(jpeg.len()<=256*1024,"Choose a smaller image for the assistant preview.");
    let asset=if production{
        if format!=ImageFormat::Png {
            let mut out=Cursor::new(Vec::new());DynamicImage::ImageRgba8(decoded.to_rgba8()).write_to(&mut out,ImageFormat::Png)?;
            bytes=out.into_inner();
        }
        Some(store_production_png(&bytes,root)?)
    }else{None};
    Ok(Attachment{name,asset,preview:format!("data:image/jpeg;base64,{}",STANDARD.encode(jpeg))})
}

// Callers validate the dimensions and encode the PNG before storing it.
pub(crate) fn store_production_png(bytes: &[u8], root: &Path) -> Result<(String, Asset)> {
    ensure!(bytes.len()<=16*1024*1024,"Decoded texture exceeds 16 MB.");
    let hash=format!("{:x}",Sha256::digest(bytes));
    let dir=root.join("assets");
    let path=dir.join(format!("{hash}.png"));
    if !path.is_file() {
        fs::create_dir_all(&dir)?;
        let mut temp=tempfile::NamedTempFile::new_in(&dir)?;
        temp.write_all(bytes)?;
        temp.persist(path)?;
    }
    Ok((format!("img-{}",&hash[..24]),Asset{hash,kind:AssetKind::Image,available:None}))
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn reference_stays_private_and_asset_round_trips(){
        let room=tempfile::tempdir().unwrap();
        let path=room.path().join("studio.png");
        DynamicImage::new_rgba8(40,30).save(&path).unwrap();
        let reference=load(path.clone(),false,room.path()).unwrap();
        assert!(reference.asset.is_none());
        assert_eq!(reference.content()[1]["type"],"input_image");
        assert!(!room.path().join("assets").exists());
        let response = json!({"data":[{"b64_json":STANDARD.encode(fs::read(&path).unwrap())}]});
        let generated_image = generated(&response,room.path()).unwrap();
        assert!(generated(&json!({"data":[]}),room.path()).is_err());
        assert!(generated(&json!({"data":[{"b64_json":"!"}]}),room.path()).is_err());
        let production=load(path.clone(),true,room.path()).unwrap();
        assert_eq!(generated_image.asset, production.asset);
        let (id,asset)=production.asset.unwrap();
        use producer_production_core::commands::{Command,Operation};
        let mut project=crate::model::RoomProject::demo();
        project.command(Command::Transaction{operations:vec![Operation::AddAsset{id:id.clone(),value:asset.clone()}]}).unwrap();
        let set=project.production.sets.get("studio").unwrap();
        let mut candidate=serde_json::to_value(set).unwrap();
        candidate["layouts"]["landscape"]["root"]["style"]=json!({"fill":{"kind":"image","asset":id,"fit":"contain"}});
        let candidate=serde_json::from_value(candidate).unwrap();
        crate::engine::set_edit_project(&project,"studio",&candidate).unwrap().compile().unwrap();
        assert_eq!(fs::read(room.path().join("assets").join(format!("{}.png",asset.hash))).unwrap(),fs::read(path).unwrap());
    }
}
