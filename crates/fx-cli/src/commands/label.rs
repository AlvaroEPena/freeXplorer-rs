use crate::args::Args;
use crate::target::{Session, TargetOptions, split_partition};
use crate::{CliError, Context, Outcome, say};

/// label <target> [partition] [new label | --clear]
///
/// Shows the volume label, or sets it. The label is the name the console and the file manager
/// show for the partition, it lives in name.txt in the root and takes up to 15 characters.
pub fn label(args: &[String], ctx: &mut Context) -> Outcome {
    let a = Args::parse(args, &TargetOptions::values(&[]))?;
    a.reject_unknown(&TargetOptions::known(&["clear", "allow-pc-disk"]))?;
    let spec = a.require(0, "target")?;
    let opts = TargetOptions::from_args(&a)?;
    let (partition, rest) = split_partition(a.positional.get(1..).unwrap_or_default());

    let new = match (rest.as_slice(), a.has("clear")) {
        ([], false) => None,
        ([], true) => Some(String::new()),
        ([text], false) => Some(text.clone()),
        _ => {
            return Err(CliError::Usage(
                "usage: label <target> [partition] [new label | --clear]".into(),
            ));
        }
    };
    if let Some(text) = &new
        && text.chars().count() > 15
    {
        return Err(CliError::Usage("a label can have 15 characters at most".into()));
    }

    let writing = new.is_some();
    let mut session = Session::open_with(spec, partition.as_deref(), writing, a.has("allow-pc-disk"), &opts)?;
    match new {
        None => match session.volume.label()?.filter(|l| !l.is_empty()) {
            Some(label) => say!(ctx, "{label}"),
            None => say!(ctx, "(no label)"),
        },
        Some(text) => {
            opts.announce(ctx, true);
            session.volume.set_label(&text)?;
            session.volume.flush()?;
            if text.is_empty() {
                say!(ctx, "label removed from {}", session.partition.name());
            } else {
                say!(ctx, "{} is now called \"{text}\"", session.partition.name());
            }
        }
    }
    Ok(0)
}
