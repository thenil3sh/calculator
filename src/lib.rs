use crate::notation::r#trait::Notation;
use dark_light::Mode;
use slint::{self, SharedString};
use std::cell::RefCell;
use std::rc::Rc;

slint::include_modules!();

mod operator;

mod calculation;

mod expression;

pub mod notation;

pub fn init_theme(window: &AppWindow) {
    window
        .global::<theme>()
        .set_dark(match dark_light::detect() {
            Mode::Dark => true,
            Mode::Light => false,
            _ => true,
        });
}

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
fn copy_to_system_clipboard(string: &str) -> Result<(), String> {
    use clipboard::{ClipboardContext, ClipboardProvider};
    let mut ctx = ClipboardContext::new()
        .map_err(|reason| format!("Error initializing clipboard : {reason}"))?;
    ctx.set_contents(string.to_string())
        .map_err(|reason| format!("Error copying : {reason}"))
}

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android"), not(feature = "wayland")))]
pub fn copy_to_clipboard(string: SharedString) {
    if let Err(reason) = copy_to_system_clipboard(string.as_str()) {
        eprintln!("{reason}");
    }
}

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android"), feature = "wayland"))]
fn build_wl_copy_command(text: &str) -> std::process::Command {
    let mut copy_command = std::process::Command::new("wl-copy");
    copy_command.arg("--").arg(text);
    copy_command
}

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android"), feature = "wayland"))]
pub fn copy_to_clipboard(string: SharedString) {
    let mut copy_command = build_wl_copy_command(string.as_str());

    match copy_command.status() {
        Ok(status) if status.success() => return,
        Ok(status) => {
            eprintln!("wl-copy exited with status {status}, falling back to system clipboard");
        }
        Err(reason) => {
            eprintln!("Error copying with wl-copy : {reason}");
        }
    }

    if let Err(reason) = copy_to_system_clipboard(string.as_str()) {
        eprintln!("{reason}");
    }
}

#[cfg(target_os = "android")]
pub fn copy_to_clipboard(_string: SharedString) {
    // x11-clipboard is unsupported on Android
}

#[cfg(target_arch = "wasm32")]
pub fn copy_to_clipboard(string: SharedString) {
    let text = string.to_string();
    wasm_bindgen_futures::spawn_local(async move {
        if let Err(err) = copy_to_web_clipboard(&text).await {
            web_sys::console::error_1(&err);
        }
    });
}

#[cfg(target_arch = "wasm32")]
async fn copy_to_web_clipboard(text: &str) -> Result<(), wasm_bindgen::JsValue> {
    let window = web_sys::window()
        .ok_or_else(|| wasm_bindgen::JsValue::from_str("Failed to access browser window"))?;
    if !window.is_secure_context() {
        return Err(wasm_bindgen::JsValue::from_str(
            "Clipboard API requires a secure (HTTPS) context",
        ));
    }
    let clipboard = window.navigator().clipboard();
    if clipboard.is_undefined() || clipboard.is_null() {
        return Err(wasm_bindgen::JsValue::from_str(
            "Clipboard API is unavailable in this browser",
        ));
    }
    let promise = clipboard.write_text(text);
    wasm_bindgen_futures::JsFuture::from(promise).await?;
    Ok(())
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    slint::android::init(app).unwrap();
    let window = AppWindow::new().unwrap();
    handle(&window);

    window.run().unwrap();
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn wasm_main() {
    let window = AppWindow::new().unwrap();
    init_theme(&window);

    if let Some(browser_window) = web_sys::window() {
        if let (Ok(w), Ok(h)) = (browser_window.inner_width(), browser_window.inner_height()) {
            if let (Some(vw), Some(vh)) = (w.as_f64(), h.as_f64()) {
                if vw > 0.0 && vh > 0.0 {
                    let reserved_h = if vw <= 910.0 { 160.0 } else { 212.0 };
                    let target_w = (vw - 24.0).clamp(300.0, 400.0) as f32;
                    let target_h = (vh - reserved_h).clamp(400.0, 600.0) as f32;
                    if target_w < 400.0 || target_h < 600.0 {
                        window
                            .window()
                            .set_size(slint::LogicalSize::new(target_w, target_h));
                    }
                }
            }
        }
    }

    handle(&window);
    window.run().unwrap();
}

fn remove_first_paren(s: &mut String) -> String {
    let mut rev: String = s.chars().rev().collect();
    if let Some(pos) = rev.find('(') {
        rev.remove(pos);
        rev = rev.chars().rev().collect();
        rev.push(' ');
        rev
    } else {
        s.to_string()
    }
}

trait TypeOfchar {
    fn is_operator(&self) -> bool;
    fn is_parenthesis(&self) -> bool;
}

impl TypeOfchar for char {
    fn is_operator(&self) -> bool {
        matches!(*self, '+' | '-' | '÷' | '×')
    }
    fn is_parenthesis(&self) -> bool {
        matches!(*self, '(' | ')')
    }
}

pub fn handle(window: &AppWindow) {
    // A string to store the original inputted expression
    let base_expression = Rc::new(RefCell::new(String::new()));

    let unclosed_paren_count = Rc::new(RefCell::new(0));
    // Counts the number of unclosed parenthesis
    // Helps with warning, deciding next parenthesis, completing expressions

    let paren_str = Rc::new(RefCell::new(String::new()));
    // An additional string that stores only the opening parentheses

    let floating_point = Rc::new(RefCell::new(false));
    // Just a flag, that stores whether floating point is already used

    // // // // The Buttons get their definition, starting from here // // // //
    let button_weak = window.as_weak();

    let pika = Rc::clone(&base_expression);
    let unclosed_paren_clone = Rc::clone(&unclosed_paren_count);
    let paren_str_clone = Rc::clone(&paren_str);
    let fp_clone = Rc::clone(&floating_point);

    // Definition for elements.touch() callback from appwindow.slint
    window.global::<elements>().on_touch(move |char| {
        let app = button_weak.upgrade().unwrap();

        // Convert the pushed button's text to a character
        let char = char.to_string().chars().next().unwrap();

        // Gain access to inner mutable values for reference clones
        let mut paren_str = paren_str_clone.borrow_mut();
        let mut paren_count = unclosed_paren_clone.borrow_mut();
        let mut points = fp_clone.borrow_mut();
        let base_expression = &mut pika.borrow_mut();

        let last_char = base_expression.chars().last().unwrap_or(' ');
        // Stores the last character pushed onto base_expression
        // This helps preventing users from pushing mal expressions, that can't be calculated
        // For example this prevents expressions like 3 +-2 or 3 * (2() 3)

        // // The check for pushed character starts here // //

        // if the incoming character is numeric or floating_point
        if char.is_numeric() || char == '.' {
            if last_char == ')' {
                base_expression.push('×');
                paren_str.push(' ');
            }

            // if incoming character is actually floating_point
            if char == '.' {
                if !*points {
                    // if last character was one of the operators
                    if (matches!(last_char, '+' | '-' | '×' | '÷' | '(' | ')')
                    // or the base expression was empty
                        || base_expression.is_empty())
                        && !*points
                    {
                        base_expression.push('0');
                        paren_str.push(' ');
                    }
                    *points = true;

                    base_expression.push('.');
                    paren_str.push(' ');
                }
            } else {
                base_expression.push(char);
                paren_str.push(' ');
            }

        // if incoming character is an operator
        } else if char.is_operator() {
            if last_char == char
                || (matches!(last_char, |'+'| '-' | '×' | '÷') && matches!(char, '+' | '÷' | '×'))
            {
                base_expression.pop();
                paren_str.pop();

            // allow minus operator if last character was ÷ or ×
            } else if matches!(last_char, '×' | '÷') && char == '-' {
                base_expression.push('(');
                paren_str.push('(');
                *paren_count += 1;

            // the plus and minus operators can replace each other
            } else if last_char == '+' && char == '-' || last_char == '-' && char == '+' {
                base_expression.pop();
                paren_str.pop();

            // ignore if last character is a floating_point
            } else if last_char == '.' {
            }

            // if base expression is empty
            if base_expression.is_empty() {
                // if base expression starts with unrary minus operator
                if char == '-' {
                    base_expression.push('(');
                    base_expression.push(char);
                    *points = false;
                    *paren_count += 1;
                    paren_str.push('(');
                    paren_str.push(' ');
                }

            // avoid pushing +, ×, ÷ to base expression last character is ( or floating_point
            } else if last_char == '(' && matches!(char, '+' | '×' | '÷') {
            } else {
                base_expression.push(char);
                *points = false;
                paren_str.push(' ');
            }

        // if clear button was pushed
        } else if char == 'C' {
            base_expression.clear();
            *points = false;
            *paren_count = 0;
            paren_str.clear();

        // if a parenthesis is being pushed into base_expression
        } else if char.is_parenthesis() {
            // if last character is a number or closing_parenthesis
            if last_char.is_numeric() || last_char == ')' {
                // push opening_parenthesis with multiplication if there's no parenthesis to close
                if *paren_count == 0 {
                    base_expression.push('×');
                    base_expression.push('(');
                    paren_str.push(' ');
                    paren_str.push('(');
                    *paren_count += 1;

                // else push closing_parenthesis if opening_parenthesis are there
                } else {
                    base_expression.push(')');
                    *paren_str = remove_first_paren(&mut paren_str);
                    paren_str.push(' ');
                    *paren_count -= 1;
                }
            } else if base_expression.is_empty() || last_char.is_operator() || last_char == '(' {
                base_expression.push('(');
                paren_str.push('(');
                *paren_count += 1;
            }

        // if backspace button was pushed
        } else if char == '<' {
            let popped = base_expression.pop().unwrap_or(' ');
            *paren_count += if popped == '(' {
                -1
            } else if popped == ')' {
                1
            } else {
                0
            };
            paren_str.pop();
        } else if char == '=' {
            // it does nothing functional here,
            // just toggles the focus between base_expression and the result
            // so, it's implementation is passed onto frontend
        }

        // update the base_expression on ui
        let _string: &str = base_expression.as_ref();
        app.global::<elements>()
            .set_text(SharedString::from(_string));

        // update the just calculated result
        app.global::<elements>().set_result(SharedString::from(
            base_expression
                .to_infix() // Break down the string into infix expression
                .solve() // Converts the expression to posfix and solves it
                .to_string(),
        ));

        // Just a debugging output of how and expression is stored
        #[cfg(debug_assertions)]
        {
            println!("{base_expression}");
            println!("{}", base_expression.to_infix());
        }

        // Push the parenthesis string to ui
        app.global::<elements>()
            .set_paren(SharedString::from(&*paren_str));

        // what to do if `=` button was pressed
        app.global::<elements>()
            .set_result_state(char == '=' && !app.global::<elements>().get_result_state());
        app.set_scroll_offset_x(0.0);

        // sets, whether to show warning
        app.global::<elements>()
            .set_unclosed_paren(*paren_count > 0);
    });

    // Definition for elements.copy() callback
    window.global::<elements>().on_copy(move |string| {
        crate::copy_to_clipboard(string);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calculation::result::CalculationResult;

    fn eval(expr: &str) -> String {
        let cell = RefCell::new(expr.to_string());
        let borrow = cell.borrow_mut();
        borrow.to_infix().solve().to_string()
    }

    #[test]
    fn basic_arithmetic_and_precedence() {
        assert_eq!(eval("2+3×4"), "14");
        assert_eq!(eval("(2+3)×4"), "20");
        assert_eq!(eval("10-3-2"), "5");
        assert_eq!(eval("8÷2+1"), "5");
    }

    #[test]
    fn unary_negative_and_decimals() {
        assert_eq!(eval("(-5)+3"), "-2");
        assert_eq!(eval("2×(-3)"), "-6");
        assert_eq!(eval("0.5+0.25"), "0.75");
    }

    #[test]
    fn edge_cases_division_by_zero_and_empty() {
        assert_eq!(eval(""), "0");
        assert_eq!(eval("5÷0"), "Infinite");
        assert_eq!(eval("0÷0"), "Indeterminate");
        assert_eq!(eval("123+"), "123");
    }

    #[test]
    fn large_result_approximation() {
        let val: f64 = 123_456_789_012_345.0;
        let approx = val.approximate();
        assert!(approx.contains('e'));
        assert!(!approx.contains("0e"));
        assert_eq!(1_000_000_000_000.0_f64.approximate(), "1e12");
    }

    #[test]
    fn remove_first_paren_behavior() {
        let mut s = String::from("( ( ");
        assert_eq!(remove_first_paren(&mut s), "(   ");
        let mut empty = String::new();
        assert_eq!(remove_first_paren(&mut empty), "");
    }

    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android"), feature = "wayland"))]
    #[test]
    fn wl_copy_uses_end_of_options_before_negative_numbers() {
        let cmd = build_wl_copy_command("-5");
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(args, ["--", "-5"]);
    }
}
