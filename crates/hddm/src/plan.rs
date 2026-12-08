use crate::{
    error::{HddmError, HddmResult},
    header::{ElementDef, HddmModel},
};

#[derive(Debug, Clone)]
pub struct ModelPlan {
    pub root: ElementPlan,
}

#[derive(Debug, Clone)]
pub struct ElementPlan {
    pub element_name: String,
    pub children: Vec<ChildPlan>,
}

#[derive(Debug, Clone)]
pub enum ChildPlan {
    Decode {
        input_index: usize,
        generated_index: usize,
        plan: ElementPlan,
    },
    Skip {
        input_index: usize,
    },
}

/// Check that the input model can be projected onto the generated model.
pub fn validate_models(input: &HddmModel, generated: &HddmModel) -> HddmResult<()> {
    build_model_plan(input, generated).map(|_| ())
}

pub fn build_model_plan(input: &HddmModel, generated: &HddmModel) -> HddmResult<ModelPlan> {
    if input.class_name != generated.class_name {
        return Err(HddmError::FormatError(format!(
            "HDDM class mismatch: file has {:?}, generated expects {:?}",
            input.class_name, generated.class_name
        )));
    }

    let (input, generated) = (&input.root, &generated.root);
    if input.name != generated.name {
        return Err(HddmError::FormatError(format!(
            "HDDM element mismatch: file has {}, generated expects {}",
            input.name, generated.name
        )));
    }

    if input.attributes != generated.attributes {
        return Err(HddmError::FormatError(format!(
            "HDDM attribute mismatch in element `{}`",
            input.name
        )));
    }
    if input.is_repeated() != generated.is_repeated() {
        return Err(HddmError::FormatError(format!(
            "HDDM list encoding mismatch in element `{}`",
            input.name
        )));
    }

    Ok(ModelPlan {
        root: build_element_plan(input, generated),
    })
}

fn build_element_plan(input: &ElementDef, generated: &ElementDef) -> ElementPlan {
    let children = input
        .children
        .iter()
        .enumerate()
        .map(|(input_index, child)| {
            let decode = generated
                .children
                .iter()
                .enumerate()
                .find(|(_, target)| target.name == child.name)
                .filter(|(_, target)| {
                    child.attributes == target.attributes
                        && child.min_occurs == target.min_occurs
                        && child.max_occurs == target.max_occurs
                        && child.fixed_attributes == target.fixed_attributes
                })
                .map(|(generated_index, target)| ChildPlan::Decode {
                    input_index,
                    generated_index,
                    plan: build_element_plan(child, target),
                });
            // The upstream readers skip the entire length-prefixed branch on a tag collision.
            decode.unwrap_or(ChildPlan::Skip { input_index })
        })
        .collect();

    ElementPlan {
        element_name: input.name.clone(),
        children,
    }
}
