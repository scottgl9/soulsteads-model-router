//! Normalize explicit policy paths without changing existing subcommand grammar.

pub(super) fn normalize(args: Vec<String>) -> Result<Vec<String>, &'static str> {
    let module = args.first().map(String::as_str);
    if matches!(module, Some("status" | "reload")) {
        return subcommand(args);
    }
    Ok(args)
}

fn is_config_flag(arg: &str) -> bool {
    arg == "--config" || arg.starts_with("--config=")
}

fn take_config(
    arg: String,
    remaining: &mut impl Iterator<Item = String>,
) -> Result<String, &'static str> {
    let path = if arg == "--config" {
        remaining.next()
    } else {
        arg.strip_prefix("--config=").map(String::from)
    };
    path.filter(|value| !value.is_empty() && !value.starts_with('-'))
        .ok_or("Supply a configuration path after --config.")
}

pub(super) fn policy(args: Vec<String>) -> Result<(bool, std::path::PathBuf), &'static str> {
    let Some(first) = args.first() else {
        return Err("Supply a Router configuration path. Run soulsteads-router --help for usage.");
    };
    if !is_config_flag(first) && !args.get(1).is_some_and(|arg| is_config_flag(arg)) {
        return match args.as_slice() {
            [path] if !path.starts_with('-') => Ok((false, path.into())),
            [flag, path] if flag == "--check-config" && !path.starts_with('-') => {
                Ok((true, path.into()))
            }
            [flag] if flag == "--check-config" => {
                Err("Supply a configuration path after --check-config.")
            }
            _ => Err(
                "Choose one Router configuration path. Run soulsteads-router --help for command usage.",
            ),
        };
    }
    let mut remaining = args.into_iter();
    let first = remaining.next().ok_or("Supply a configuration path.")?;
    let (flag, prefix) = if first == "--check-config" {
        (
            remaining
                .next()
                .ok_or("Supply a configuration path after --check-config.")?,
            true,
        )
    } else {
        (first, false)
    };
    let path = take_config(flag, &mut remaining)?;
    let check = match (prefix, remaining.next().as_deref(), remaining.next()) {
        (check, None, None) => check,
        (false, Some("--check-config"), None) => true,
        _ => return Err("Use one configuration path and at most one --check-config flag."),
    };
    Ok((check, path.into()))
}

fn subcommand(args: Vec<String>) -> Result<Vec<String>, &'static str> {
    let mut args = args.into_iter();
    let command = args.next().ok_or("Choose a Router command.")?;
    let mut path = None;
    let mut json = false;
    while let Some(arg) = args.next() {
        if command == "status" && arg == "--json" && !json {
            json = true;
        } else if is_config_flag(&arg) && path.is_none() {
            path = Some(take_config(arg, &mut args)?);
        } else if !arg.is_empty() && !arg.starts_with('-') && path.is_none() {
            path = Some(arg);
        } else {
            return Err(
                "Choose one configuration path. See soulsteads-router status --help or soulsteads-router --help.",
            );
        }
    }
    let mut result = vec![command];
    if result[0] == "reload" && path.is_none() {
        return Err(
            "Supply the running policy path with soulsteads-router reload [--config] CONFIG.yaml.",
        );
    }
    result.extend(path);
    if json {
        result.push("--json".into());
    }
    Ok(result)
}
